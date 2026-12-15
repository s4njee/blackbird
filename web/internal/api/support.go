package api

import (
	"context"
	"fmt"
	"net/http"
	"path/filepath"
	"slices"
	"strconv"
	"strings"
	"time"

	"golang.org/x/sys/unix"

	"blackbird/web/internal/auth"
	"blackbird/web/internal/engine"
	"blackbird/web/internal/extract"
	"blackbird/web/internal/httpx"
	"blackbird/web/internal/rpc"
	"blackbird/web/internal/support"
	"blackbird/web/protocol"
)

func admin(handler http.HandlerFunc) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		user, _ := auth.PrincipalFrom(r.Context())
		if user.Role != auth.RoleAdmin {
			httpx.Error(w, http.StatusForbidden, "administrator access required")
			return
		}
		handler(w, r)
	}
}

func (s *Server) journalEvent(event engine.Event) {
	var source, summary string
	switch event.Kind {
	case engine.EventCommandAudit:
		source, summary = "audit", "Torrent command"
	case engine.EventCommandFailed:
		source, summary = "audit", "Torrent command failed"
	case engine.EventMessageChanged:
		source, summary = "rtorrent-rpc", "Torrent status message from rTorrent"
	case engine.EventErrored, engine.EventCompleted:
		source, summary = "blackbird", "Torrent state changed"
	case engine.EventFiles:
		if event.UserID == "automation" || event.UserID == "autoextract" {
			return // watch/extraction records include the job and stage
		}
		source, summary = "blackbird", "Torrent file operation"
	default:
		return // high-frequency state changes remain in the torrent log
	}
	s.journal.Append(protocol.SystemLogEntry{At: event.At, Source: source, Level: string(event.Level), Message: event.Message, Summary: summary, Hash: event.Hash})
}

func (s *Server) getSystemLog(w http.ResponseWriter, r *http.Request) {
	q := r.URL.Query()
	entries, err := s.journal.Recent()
	out := protocol.SystemLog{Entries: []protocol.SystemLogEntry{}, Retained: err == nil,
		HostLog: "External rTorrent host log isn’t available. rTorrent RPC messages are shown separately."}
	if s.rtorrent == nil && s.daemon == nil {
		out.HostLog = "No rTorrent daemon is configured."
	}
	if s.rtorrent != nil {
		out.HostLog = "Showing recent stdout and stderr from the managed rTorrent."
		host, err := support.Tail(filepath.Join(s.rtorrentCfg.Dir, "rtorrent.log"), 250, time.Now())
		if err != nil {
			out.HostLog = "The managed rTorrent log is not readable yet."
		}
		entries = append(entries, host...)
	}
	limit := 300
	if n, err := strconv.Atoi(q.Get("limit")); err == nil && n > 0 {
		limit = min(n, 500)
	}
	oldest := time.Time{}
	if n, err := strconv.Atoi(q.Get("hours")); err == nil && n > 0 && n <= 24*30 {
		oldest = time.Now().Add(-time.Duration(n) * time.Hour)
	}
	needle := strings.ToLower(q.Get("q"))
	slices.Reverse(entries) // keep newer entries first when they share a timestamp
	slices.SortStableFunc(entries, func(a, b protocol.SystemLogEntry) int { return b.At.Compare(a.At) })
	for _, entry := range entries {
		if entry.At.Before(oldest) || (q.Get("source") != "" && entry.Source != q.Get("source")) ||
			(q.Get("level") != "" && entry.Level != q.Get("level")) ||
			(needle != "" && !strings.Contains(strings.ToLower(entry.Message+" "+entry.Hash+" "+entry.JobID), needle)) {
			continue
		}
		out.Entries = append(out.Entries, entry)
		if len(out.Entries) == limit {
			break
		}
	}
	if q.Get("export") == "1" {
		w.Header().Set("Cache-Control", "no-store")
		w.Header().Set("Content-Type", "text/plain; charset=utf-8")
		w.Header().Set("Content-Disposition", `attachment; filename="blackbird-system-log.txt"`)
		fmt.Fprintln(w, "Blackbird System Log — redacted")
		for _, entry := range out.Entries {
			fmt.Fprintf(w, "%s  %s  %s  %s\n", entry.At.UTC().Format(time.RFC3339), entry.Level, entry.Source, entry.Summary)
		}
		return
	}
	httpx.WriteJSON(w, http.StatusOK, out)
}

func (s *Server) getDiagnostics(w http.ResponseWriter, r *http.Request) {
	ctx, cancel := context.WithTimeout(r.Context(), 5*time.Second)
	defer cancel()
	httpx.WriteJSON(w, http.StatusOK, s.diagnostics(ctx))
}

func (s *Server) diagnostics(ctx context.Context) protocol.DiagnosticReport {
	out := protocol.DiagnosticReport{At: time.Now().UTC(), Checks: []protocol.DiagnosticCheck{},
		ExternalPortCheck: s.cfg.PortCheck.ExternalURL != ""}
	var report strings.Builder
	fmt.Fprintf(&report, "Blackbird Diagnostics — redacted\nChecked %s\n", out.At.Format(time.RFC3339))
	add := func(group, id, label, status, evidence, next string, private ...string) {
		fmt.Fprintf(&report, "\n%s · %s · %s\n%s\n%s\n", group, label, status, evidence, next)
		if len(private) > 0 && private[0] != "" {
			evidence += " — " + support.Clean(private[0])
		}
		out.Checks = append(out.Checks, protocol.DiagnosticCheck{ID: id, Group: group, Label: label, Status: status, Evidence: evidence, Next: next})
	}
	snapshot := s.source.Snapshot()
	connection := snapshot.Connection
	switch {
	case s.daemon == nil:
		add("Daemon", "rpc", "RPC connection", "unavailable", "No rTorrent daemon is configured.", "Configure a managed daemon or set the daemon URL.")
	case connection.Phase == engine.Connected:
		add("Daemon", "rpc", "RPC connection", "pass", "rTorrent responds over RPC.", "No action needed.", fmt.Sprintf("rTorrent %s · %v RPC", connection.Daemon.Version, connection.Daemon.Protocol))
	case connection.Phase == engine.Connecting && connection.Error == "":
		add("Daemon", "rpc", "RPC connection", "warning", "rTorrent is connecting.", "Wait briefly and run checks again.")
	default:
		evidence, next := connectionHint(connection.Error)
		add("Daemon", "rpc", "RPC connection", "failure", evidence, next, connection.Error)
	}
	if warnings := s.cfg.Warnings(); len(warnings) > 0 {
		add("Daemon", "config", "Configuration", "warning", "The server reported configuration warnings.", "Review the warnings and the server configuration.", strings.Join(warnings, " · "))
	} else {
		add("Daemon", "config", "Configuration", "pass", "No configuration warnings were reported.", "No action needed.")
	}

	folderCheck := func(group, id, label, path string, write bool) {
		status, evidence, next := directoryAccess(path, write)
		add(group, id, label, status, evidence, next, path)
	}
	roots := s.roots.List()
	if len(roots) == 0 {
		add("Storage", "roots", "Download roots", "unavailable", "No file storage is configured. RPC access alone doesn’t provide access to torrent data.", "Mount the daemon’s storage and configure download_roots.")
	}
	for i, path := range roots {
		folderCheck("Storage", fmt.Sprintf("root-%d", i), fmt.Sprintf("Download root %d", i+1), path, true)
	}
	if snapPath := snapshot.Global.DefaultDirectory; snapPath != "" {
		if _, _, err := s.roots.Resolve(snapPath); err != nil {
			add("Storage", "default-dir", "rTorrent download directory", "unavailable", "The daemon’s default directory is outside the configured download roots.", "Mount the same path on the web server and add an appropriate download root.", snapPath)
		} else {
			folderCheck("Storage", "default-dir", "rTorrent download directory", snapPath, true)
		}
	}
	folders := s.state.watchFolders()
	if len(folders) == 0 {
		add("Automation", "watch", "Watch folders", "unavailable", "No watch folders are configured.", "Add a rule in Settings → Directories if you want automatic imports.")
	}
	for i, folder := range folders {
		id, label := fmt.Sprintf("watch-%d", i), fmt.Sprintf("Watch folder %d", i+1)
		if !s.insideRoots(folder.Path) {
			add("Automation", id, label, "failure", "The watch path is outside the configured download roots.", "Fix the watch path or its filesystem mount.", folder.Path)
		} else {
			folderCheck("Automation", id, label, folder.Path, true)
		}
	}
	zip, rar := extract.Available()
	for _, tool := range []struct {
		id, label, binary string
		available         bool
	}{{"zip", "ZIP extraction", "bsdtar", zip}, {"rar", "RAR extraction", "unrar", rar}} {
		if tool.available {
			add("Automation", tool.id, tool.label, "pass", tool.binary+" is executable on this host.", "No action needed.")
		} else {
			add("Automation", tool.id, tool.label, "unavailable", tool.binary+" is not on this host’s PATH.", "Install "+tool.binary+" on the web server and refresh.")
		}
	}
	s.extract.mu.Lock()
	output := s.extract.data.Options.Directory
	s.extract.mu.Unlock()
	if output != "" {
		folderCheck("Storage", "extract-output", "AutoExtract output", output, true)
	}

	queue := snapshot.Queue
	switch {
	case queue.Enforcing:
		add("Automation", "queue", "Download queue", "pass", "This server owns and enforces the queue.", "No action needed.")
	case queue.Owner != "":
		add("Automation", "queue", "Download queue", "warning", "Another Blackbird process owns the queue.", "Manage the queue on its owner to avoid competing settings.")
	case queue.Config.Enabled:
		add("Automation", "queue", "Download queue", "warning", "Queueing is enabled, but no owner is currently enforcing it.", "Check the daemon connection and refresh after lease acquisition.")
	default:
		add("Automation", "queue", "Download queue", "unavailable", "The queue is disabled.", "Enable it in Settings → Queue if desired.")
	}
	if schedule := s.state.transferSchedule(); schedule != nil && schedule.Enabled {
		if connection.Phase == engine.Connected && s.daemon != nil {
			add("Automation", "schedule", "Transfer scheduler", "pass", "The weekly schedule is enabled.", "Review its active mode and next change in Settings → Schedule.", string(s.daemon.engine.TransferMode(time.Now()))+" · "+schedule.Timezone)
		} else {
			add("Automation", "schedule", "Transfer scheduler", "warning", "The weekly schedule is enabled, but it cannot be applied without a daemon connection.", "Restore the rTorrent connection.", schedule.Timezone)
		}
	} else {
		add("Automation", "schedule", "Transfer scheduler", "unavailable", "The weekly schedule is disabled.", "Enable it in Settings → Schedule if desired.")
	}
	if connection.Phase == engine.Connected && s.daemon != nil {
		state, evidence := s.checkMoveHooks(ctx)
		add("Automation", "move-hooks", "Move-on-completion hooks", state, evidence, "Save a move-on-completion setting or retry the affected import to install the hooks if needed.")
	} else {
		add("Automation", "move-hooks", "Move-on-completion hooks", "unavailable", "Cannot inspect daemon hooks while disconnected.", "Restore the RPC connection and refresh.")
	}

	port := s.hub.PortStatus()
	switch {
	case connection.Phase != engine.Connected || snapshot.Global.ListenPort <= 0:
		add("Network", "port", "Incoming peer port", "unavailable", "The daemon is disconnected or has not reported a listen port.", "Check the daemon and its peer port configuration.")
	case port == nil || port.Status == engine.PortUnknown:
		add("Network", "port", "Incoming peer port", "warning", "There isn’t enough evidence yet to tell whether peers can reach rTorrent.", "Wait for peer activity or run the configured external check.", fmt.Sprintf("Port %d", snapshot.Global.ListenPort))
	case port.Status == engine.PortOpen:
		add("Network", "port", "Incoming peer port", "pass", "Recent observations indicate that the port is reachable.", "No action needed.", port.How)
	default:
		add("Network", "port", "Incoming peer port", "warning", "Recent observations don’t establish that the port is reachable.", "Check the firewall and port forwarding.", port.How)
	}
	out.Redacted = report.String()
	return out
}

func connectionHint(problem string) (string, string) {
	p := strings.ToLower(problem)
	switch {
	case strings.Contains(p, "no such file") || strings.Contains(p, "not found"):
		return "The configured socket or endpoint was not found.", "Verify the socket path and that rTorrent is running."
	case strings.Contains(p, "permission denied") || strings.Contains(p, "403") || strings.Contains(p, "401") || strings.Contains(p, "unauthoriz"):
		return "The RPC request was denied.", "Check socket permissions or the RPC account and proxy authentication."
	case strings.Contains(p, "refused"):
		return "The RPC connection was refused.", "Verify the address and whether rTorrent is listening."
	case strings.Contains(p, "certificate") || strings.Contains(p, "tls"):
		return "TLS could not be verified.", "Check the RPC server’s certificate and hostname."
	default:
		return "The RPC connection is not ready.", "Verify the daemon is running and review the connection error."
	}
}

func directoryAccess(path string, write bool) (string, string, string) {
	info, err := filepath.EvalSymlinks(path)
	if err != nil {
		return "failure", "The directory cannot be resolved on this host.", "Check the configured path and mount."
	}
	var stat unix.Stat_t
	if err := unix.Stat(info, &stat); err != nil || stat.Mode&unix.S_IFMT != unix.S_IFDIR {
		return "failure", "The path is not a directory.", "Point the setting to an existing directory."
	}
	if err := unix.Access(info, unix.R_OK|unix.X_OK); err != nil {
		return "failure", "The directory is not readable or traversable.", "Grant the Blackbird process read and search permission."
	}
	if write && unix.Access(info, unix.W_OK) != nil {
		return "warning", "The directory is readable, but not writable.", "Grant write permission or use a writable mount for file operations."
	}
	return "pass", "The directory is accessible to Blackbird without writing a test file.", "No action needed."
}

func (s *Server) checkMoveHooks(ctx context.Context) (string, string) {
	client, err := s.daemon.Client(ctx)
	if err != nil {
		return "unavailable", "Could not query the daemon’s handler registry."
	}
	calls := []rpc.Call{
		{Method: "method.has_key", Params: []any{"", "event.download.finished", "rstorrent_move"}},
		{Method: "method.has_key", Params: []any{"", "event.download.hash_done", "rstorrent_move"}},
	}
	results, err := client.Batch(ctx, calls, nil)
	if err != nil || len(results) != len(calls) {
		return "unavailable", "Could not query the daemon’s handler registry."
	}
	present := 0
	for _, result := range results {
		if result.Fault != nil {
			return "unavailable", "rTorrent did not expose the requested handler registry through RPC."
		}
		if n, _ := result.Value.(int64); n != 0 {
			present++
		}
	}
	if present == len(calls) {
		return "pass", "Both completion and hash-check handlers are registered."
	}
	return "warning", fmt.Sprintf("%d of %d handlers are registered. This is normal before the first use of move-on-completion.", present, len(calls))
}

func (s *Server) testDiagnosticPort(w http.ResponseWriter, r *http.Request) {
	port := s.source.Snapshot().Global.ListenPort
	if s.cfg.PortCheck.ExternalURL == "" || port <= 0 || s.source.Snapshot().Connection.Phase != engine.Connected {
		httpx.Error(w, http.StatusServiceUnavailable, "the external checker is not configured or rTorrent has no active listen port")
		return
	}
	opened, _, err := s.externalPortCheck(r.Context(), port)
	if err != nil {
		httpx.Error(w, http.StatusBadGateway, "the configured external checker did not return a verdict")
		return
	}
	out := protocol.PortStatus{Status: engine.PortClosed, How: "The configured external checker couldn’t reach the port."}
	if opened {
		out = protocol.PortStatus{Status: engine.PortOpen, How: "The configured external checker reached the port."}
	}
	httpx.WriteJSON(w, http.StatusOK, out)
}
