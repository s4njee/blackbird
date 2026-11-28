package api

import (
	"context"
	"errors"
	"fmt"
	"net/http"
	"path/filepath"
	"strings"
	"time"

	"rstorrent/web/internal/auth"
	"rstorrent/web/internal/engine"
	"rstorrent/web/internal/fsops"
	"rstorrent/web/internal/httpx"
	"rstorrent/web/internal/rpc"
	"rstorrent/web/protocol"
)

// dataPath is where a torrent's data lives: the torrent's own folder for a
// multi-file torrent, or the file itself.
func dataPath(t engine.Torrent) string {
	if t.Flags.Has(engine.MultiFile) {
		return t.Directory
	}
	return filepath.Join(t.Directory, t.Name)
}

// fileTargets resolves targets and checks each one's data path with the
// guard. Data shared with a torrent outside the request is refused.
func (s *Server) fileTargets(targets protocol.Targets) ([]engine.Torrent, []string, []protocol.Failure, error) {
	rows := s.source.Snapshot().Rows
	hashes, err := resolve(targets, rows)
	if err != nil {
		return nil, nil, nil, err
	}
	selected := make(map[string]bool, len(hashes))
	for _, hash := range hashes {
		selected[hash] = true
	}
	byHash := make(map[string]engine.Torrent, len(rows))
	var others []string
	for _, row := range rows {
		byHash[row.Hash] = row
		if !selected[row.Hash] && row.Flags.Has(engine.HasStatic) && row.Directory != "" {
			others = append(others, dataPath(row))
		}
	}
	var ok []engine.Torrent
	var paths []string
	var failed []protocol.Failure
	for _, hash := range hashes {
		row, known := byHash[hash]
		switch {
		case !known:
			failed = append(failed, protocol.Failure{Hash: hash, Fault: "torrent is not in rtorrent's session"})
			continue
		case !row.Flags.Has(engine.HasStatic) || row.Directory == "":
			failed = append(failed, protocol.Failure{Hash: hash, Fault: "the torrent's location isn't known yet; try again shortly"})
			continue
		}
		path, err := s.roots.Guard(dataPath(row), others)
		if err != nil {
			failed = append(failed, protocol.Failure{Hash: hash, Fault: err.Error()})
			continue
		}
		ok, paths = append(ok, row), append(paths, path)
	}
	return ok, paths, failed, nil
}

func (s *Server) remove(w http.ResponseWriter, r *http.Request) {
	var request protocol.RemoveRequest
	if !httpx.DecodeJSON(w, r, &request) {
		return
	}
	if !request.WithData {
		hashes, err := resolve(request.Targets, s.source.Snapshot().Rows)
		if err != nil {
			httpx.Error(w, http.StatusBadRequest, "%v", err)
			return
		}
		if len(hashes) == 0 {
			httpx.WriteJSON(w, http.StatusOK, protocol.BatchResult{OK: []string{}, Failed: []protocol.Failure{}})
			return
		}
		s.audit(r, "remove", hashes)
		result, status, err := s.runCommand(r.Context(), engine.Command{Action: engine.Remove, Hashes: hashes})
		if err != nil {
			httpx.Error(w, status, "%v", err)
			return
		}
		httpx.WriteJSON(w, http.StatusOK, result)
		return
	}

	if s.roots.Empty() {
		httpx.Error(w, http.StatusConflict, "%v", fsops.ErrNoRoots)
		return
	}
	rows, paths, failed, err := s.fileTargets(request.Targets)
	if err != nil {
		httpx.Error(w, http.StatusBadRequest, "%v", err)
		return
	}
	result := protocol.BatchResult{OK: []string{}, Failed: append([]protocol.Failure{}, failed...)}
	if len(rows) == 0 {
		httpx.WriteJSON(w, http.StatusOK, result)
		return
	}
	hashes := make([]string, len(rows))
	pathOf := map[string]string{}
	for i, row := range rows {
		hashes[i], pathOf[row.Hash] = row.Hash, paths[i]
	}
	s.audit(r, "remove-with-data", hashes, "trash", s.cfg.TrashDir != "")
	// Erase first, so rtorrent has closed the files before they go.
	erased, status, err := s.runCommand(r.Context(), engine.Command{Action: engine.Remove, Hashes: hashes})
	if err != nil {
		httpx.Error(w, status, "%v", err)
		return
	}
	result.Failed = append(result.Failed, erased.Failed...)
	principal, _ := auth.PrincipalFrom(r.Context())
	for _, hash := range erased.OK {
		if err := fsops.Remove(pathOf[hash], s.cfg.TrashDir); err != nil {
			fault := "removed from rtorrent, but deleting the data failed: " + err.Error()
			result.Failed = append(result.Failed, protocol.Failure{Hash: hash, Fault: fault})
			s.daemon.engine.Record(engine.Error, hash, principal.Name, fault)
			continue
		}
		verb := "Deleted"
		if s.cfg.TrashDir != "" {
			verb = "Moved to the trash:"
		}
		s.log.Info("removed torrent data", "user", principal.Name, "hash", hash, "path", pathOf[hash], "trash", s.cfg.TrashDir != "")
		s.daemon.engine.Record(engine.Info, hash, principal.Name, verb+" "+pathOf[hash])
		result.OK = append(result.OK, hash)
	}
	httpx.WriteJSON(w, http.StatusOK, result)
}

// moveJob is one torrent being moved.
type moveJob struct {
	row    engine.Torrent
	source string // resolved data path, when data moves
}

func (s *Server) move(w http.ResponseWriter, r *http.Request) {
	var request protocol.MoveRequest
	if !httpx.DecodeJSON(w, r, &request) {
		return
	}
	if !filepath.IsAbs(request.Directory) || strings.ContainsAny(request.Directory, "\x00\n\r") {
		httpx.Error(w, http.StatusBadRequest, "directory must be an absolute path")
		return
	}
	if s.daemon == nil {
		httpx.Error(w, http.StatusServiceUnavailable, "%v", errNoDaemon)
		return
	}
	moveData := request.MoveData == nil || *request.MoveData
	recheck := request.Recheck != nil && *request.Recheck
	directory := filepath.Clean(request.Directory)
	result := protocol.BatchResult{OK: []string{}, Failed: []protocol.Failure{}}
	var jobs []moveJob
	if moveData {
		if s.roots.Empty() {
			httpx.Error(w, http.StatusConflict, "%v", fsops.ErrNoRoots)
			return
		}
		resolved, _, err := s.roots.Resolve(directory)
		if err != nil {
			httpx.Error(w, http.StatusBadRequest, "destination: %v", err)
			return
		}
		directory = resolved
		rows, paths, failed, err := s.fileTargets(request.Targets)
		if err != nil {
			httpx.Error(w, http.StatusBadRequest, "%v", err)
			return
		}
		result.Failed = append(result.Failed, failed...)
		for i, row := range rows {
			if fsops.Overlaps(paths[i], directory) {
				result.Failed = append(result.Failed, protocol.Failure{Hash: row.Hash, Fault: "the destination is inside the data being moved, or is its location already"})
				continue
			}
			jobs = append(jobs, moveJob{row: row, source: paths[i]})
		}
	} else {
		rows := s.source.Snapshot().Rows
		hashes, err := resolve(request.Targets, rows)
		if err != nil {
			httpx.Error(w, http.StatusBadRequest, "%v", err)
			return
		}
		for _, hash := range hashes {
			if row, ok := s.source.Torrent(hash); ok {
				jobs = append(jobs, moveJob{row: row})
			} else {
				result.Failed = append(result.Failed, protocol.Failure{Hash: hash, Fault: "torrent is not in rtorrent's session"})
			}
		}
	}
	hashes := make([]string, len(jobs))
	for i, job := range jobs {
		hashes[i] = job.row.Hash
		result.OK = append(result.OK, job.row.Hash)
	}
	if len(jobs) > 0 {
		s.audit(r, "move", hashes, "directory", directory, "data", moveData)
		principal, _ := auth.PrincipalFrom(r.Context())
		// Moves outlive the request; progress and failures arrive as events.
		go s.runMoves(auth.WithPrincipal(context.WithoutCancel(r.Context()), principal), jobs, directory, moveData, recheck)
	}
	httpx.WriteJSON(w, http.StatusOK, result)
}

// runMoves moves torrents one at a time, server-wide, so two requests
// never move the same disk's data concurrently.
func (s *Server) runMoves(ctx context.Context, jobs []moveJob, directory string, moveData, recheck bool) {
	s.moveMu.Lock()
	defer s.moveMu.Unlock()
	for _, job := range jobs {
		s.moveOne(ctx, job, directory, moveData, recheck)
	}
	s.daemon.engine.Refresh()
}

func (s *Server) moveOne(ctx context.Context, job moveJob, directory string, moveData, recheck bool) {
	principal, _ := auth.PrincipalFrom(ctx)
	hash := job.row.Hash
	note := func(level engine.EventLevel, format string, args ...any) {
		s.daemon.engine.Record(level, hash, principal.Name, fmt.Sprintf(format, args...))
	}
	command := func(action engine.Action) error {
		result, _, err := s.runCommand(ctx, engine.Command{Action: action, Hashes: []string{hash}})
		if err == nil && len(result.Failed) > 0 {
			err = errors.New(result.Failed[0].Fault)
		}
		return err
	}
	wasRunning := job.row.Flags.Has(engine.Started)
	restore := func() {
		if wasRunning {
			if err := command(engine.Start); err != nil {
				note(engine.Warn, "Couldn't restart after the move: %v", err)
			}
		}
	}
	note(engine.Info, "Moving to %s", directory)
	if err := command(engine.Stop); err != nil {
		note(engine.Error, "Move failed: couldn't stop the torrent: %v", err)
		return
	}

	newPath := ""
	if moveData {
		var lastNote time.Time
		var err error
		newPath, err = fsops.Move(job.source, directory, func(copied, total int64) {
			if time.Since(lastNote) > 10*time.Second {
				lastNote = time.Now()
				note(engine.Info, "Copying data: %d%%", copied*100/max(total, 1))
			}
		})
		if err != nil {
			note(engine.Error, "Move failed, nothing changed: %v", err)
			restore()
			return
		}
	}

	call := rpc.DownloadDirectorySet(hash, directory)
	if moveData && job.row.Flags.Has(engine.MultiFile) {
		// Point at the moved folder exactly, whatever its name.
		call = rpc.DownloadDirectoryBaseSet(hash, newPath)
	}
	if err := s.callOne(ctx, call); err != nil {
		if moveData {
			if _, back := fsops.Move(newPath, filepath.Dir(job.source), nil); back != nil {
				note(engine.Error, "Move failed and the data couldn't be moved back from %s: %v", newPath, back)
				return
			}
		}
		note(engine.Error, "Move failed, nothing changed: rtorrent refused the new directory: %v", err)
		restore()
		return
	}
	if recheck {
		if err := command(engine.Recheck); err != nil {
			note(engine.Warn, "Moved, but the recheck didn't start: %v", err)
		}
	}
	restore()
	note(engine.Info, "Moved to %s", directory)
}

// callOne sends one RPC call through the server's client.
func (s *Server) callOne(ctx context.Context, call rpc.Call) error {
	client, err := s.daemon.Client(ctx)
	if err != nil {
		return s.daemon.check(err)
	}
	_, err = client.Call(ctx, call.Method, call.Params...)
	return s.daemon.check(err)
}

func (s *Server) complete(w http.ResponseWriter, r *http.Request) {
	paths, err := s.roots.Complete(r.URL.Query().Get("path"), 50)
	switch {
	case errors.Is(err, fsops.ErrNoRoots):
		httpx.Error(w, http.StatusConflict, "%v", err)
	case err != nil:
		httpx.Error(w, http.StatusBadRequest, "%v", err)
	default:
		if paths == nil {
			paths = []string{}
		}
		httpx.WriteJSON(w, http.StatusOK, protocol.CompletePath{Paths: paths})
	}
}
