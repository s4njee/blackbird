package api

import (
	"context"
	"errors"
	"net/http"

	"rstorrent/web/internal/automation"
	"rstorrent/web/internal/engine"
	"rstorrent/web/internal/httpx"
	"rstorrent/web/protocol"
)

// automationExecutor runs the automation runner's commands on the same
// path as REST actions: an audit line, the engine's command queue, and a
// wait for per-torrent results.
type automationExecutor struct{ s *Server }

func (a automationExecutor) Command(ctx context.Context, command engine.Command) (engine.CommandReport, error) {
	s := a.s
	first := command.Hashes[:min(5, len(command.Hashes))]
	s.log.Info("audit", "user", command.UserID, "address", "server", "action", string(command.Action),
		"count", len(command.Hashes), "hashes", first)
	reply, err := s.daemon.engine.QueueCommand(command)
	if err != nil {
		return engine.CommandReport{}, err
	}
	wait, cancel := context.WithTimeout(ctx, commandTimeout)
	defer cancel()
	select {
	case report := <-reply:
		return report, nil
	case <-wait.Done():
		return engine.CommandReport{}, errors.New("rtorrent didn't answer in time")
	}
}

// automationPreview reports what the automation rules would do now,
// without doing it (the settings pages show it before saving).
func (s *Server) automationPreview(w http.ResponseWriter, r *http.Request) {
	if s.automation == nil {
		httpx.Error(w, http.StatusServiceUnavailable, "%v", errNoDaemon)
		return
	}
	planned, err := s.automation.DryRun(r.Context())
	if errors.Is(err, engine.ErrDisconnected) {
		httpx.Error(w, http.StatusServiceUnavailable, "%v", err)
		return
	}
	if err != nil {
		httpx.Error(w, http.StatusInternalServerError, "%v", err)
		return
	}
	httpx.WriteJSON(w, http.StatusOK, previewOf(planned))
}

func previewOf(planned []automation.Planned) protocol.AutomationPreview {
	preview := protocol.AutomationPreview{Actions: []protocol.AutomationAction{}}
	for _, p := range planned {
		preview.Actions = append(preview.Actions, protocol.AutomationAction{Rule: p.Rule, Reason: p.Reason, Hashes: p.Hashes, Blocked: p.Blocked})
	}
	return preview
}
