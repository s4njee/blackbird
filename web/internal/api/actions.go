package api

import (
	"context"
	"errors"
	"fmt"
	"net/http"
	"time"

	"blackbird/web/internal/auth"
	"blackbird/web/internal/automation"
	"blackbird/web/internal/engine"
	"blackbird/web/internal/httpx"
	"blackbird/web/protocol"
)

// commandTimeout bounds how long a request waits for the engine to report.
const commandTimeout = 2 * time.Minute

// mutation wraps a state-changing handler: sign-in, Origin, CSRF and
// Idempotency-Key.
func (s *Server) mutation(handler http.HandlerFunc) http.Handler {
	return s.auth.RequireMutation(s.idempotent(handler))
}

// read wraps a read-only handler.
func (s *Server) read(handler http.HandlerFunc) http.Handler {
	return s.auth.Require(handler)
}

// audit records a mutation in the server log: who, what, how many, and the
// first five hashes.
func (s *Server) audit(r *http.Request, action string, hashes []string, attrs ...any) {
	principal, _ := auth.PrincipalFrom(r.Context())
	first := hashes[:min(5, len(hashes))]
	s.log.Info("audit", append([]any{
		"user", principal.Name, "address", s.auth.ClientIP(r), "action", action,
		"count", len(hashes), "hashes", first,
	}, attrs...)...)
}

// engineAction maps a REST action to an engine command.
func engineAction(request protocol.ActionRequest) (engine.Command, error) {
	command := engine.Command{}
	switch request.Action {
	case "start":
		command.Action = engine.Start
	case "pause":
		command.Action = engine.Pause
	case "stop":
		command.Action = engine.Stop
	case "recheck":
		command.Action = engine.Recheck
	case "reannounce":
		command.Action = engine.Reannounce
	case "force_start":
		command.Action = engine.ForceStart
	case "set_label":
		if request.Label == nil {
			return command, errors.New("set_label needs label")
		}
		command.Action, command.Label = engine.SetLabel, *request.Label
	case "add_tags", "remove_tags", "set_tags":
		command.Action = map[string]engine.Action{"add_tags": engine.AddTags, "remove_tags": engine.RemoveTags, "set_tags": engine.SetTags}[request.Action]
		if request.Tags == nil {
			return command, fmt.Errorf("%s needs tags", request.Action)
		}
		tags, err := engine.NormalizeTags(request.Tags)
		if err != nil {
			return command, err
		}
		command.Tags = tags
	case "set_priority":
		if request.Priority == nil || *request.Priority > 3 {
			return command, errors.New("set_priority needs priority 0–3 (off, low, normal, high)")
		}
		command.Action, command.Priority = engine.SetPriority, *request.Priority
	case "set_limits":
		limits := protocol.ShareLimits{}
		if request.Limits != nil {
			limits = *request.Limits
		}
		if err := automation.ValidLimits(limits); err != nil {
			return command, err
		}
		command.Action, command.Limits = engine.SetLimits, automation.EncodeLimits(limits)
	case "queue_move":
		switch {
		case (request.QueueMove == nil) == (request.QueuePosition == nil):
			return command, errors.New("queue_move needs either queueMove or queuePosition")
		case request.QueueMove != nil:
			command.Move = *request.QueueMove
		case *request.QueuePosition == 0:
			return command, errors.New("queuePosition starts at 1")
		default:
			command.Position = *request.QueuePosition
		}
		command.Action = engine.QueueMove
	default:
		return command, errors.New("unknown action " + request.Action)
	}
	if request.Action != "set_label" && request.Label != nil ||
		request.Action != "set_priority" && request.Priority != nil ||
		request.Action != "queue_move" && (request.QueueMove != nil || request.QueuePosition != nil) ||
		request.Action != "set_limits" && request.Limits != nil {
		return command, errors.New("the request has options that don't belong to " + request.Action)
	}
	return command, nil
}

func (s *Server) actions(w http.ResponseWriter, r *http.Request) {
	var request protocol.ActionRequest
	if !httpx.DecodeJSON(w, r, &request) {
		return
	}
	command, err := engineAction(request)
	if err != nil {
		httpx.Error(w, http.StatusBadRequest, "%v", err)
		return
	}
	hashes, err := resolve(request.Targets, s.source.Snapshot().Rows)
	if err != nil {
		httpx.Error(w, http.StatusBadRequest, "%v", err)
		return
	}
	if len(hashes) == 0 {
		httpx.WriteJSON(w, http.StatusOK, protocol.BatchResult{OK: []string{}, Failed: []protocol.Failure{}})
		return
	}
	command.Hashes = hashes
	s.audit(r, request.Action, hashes)
	result, status, err := s.runCommand(r.Context(), command)
	if err != nil {
		httpx.Error(w, status, "%v", err)
		return
	}
	httpx.WriteJSON(w, http.StatusOK, result)
}

// runCommand queues an engine command for the signed-in user and waits for
// its per-hash report.
func (s *Server) runCommand(ctx context.Context, command engine.Command) (protocol.BatchResult, int, error) {
	if s.daemon == nil {
		return protocol.BatchResult{}, http.StatusServiceUnavailable, errNoDaemon
	}
	principal, _ := auth.PrincipalFrom(ctx)
	command.UserID = principal.Name
	reply, err := s.daemon.engine.QueueCommand(command)
	switch {
	case errors.Is(err, engine.ErrDisconnected) || errors.Is(err, engine.ErrCommandQueueFull):
		return protocol.BatchResult{}, http.StatusServiceUnavailable, err
	case err != nil:
		return protocol.BatchResult{}, http.StatusBadRequest, err
	}
	wait, cancel := context.WithTimeout(ctx, commandTimeout)
	defer cancel()
	select {
	case report := <-reply:
		result := protocol.BatchResult{OK: []string{}, Failed: []protocol.Failure{}}
		for _, r := range report.Results {
			if r.Error == "" {
				result.OK = append(result.OK, r.Hash)
			} else {
				result.Failed = append(result.Failed, protocol.Failure{Hash: r.Hash, Fault: r.Error})
			}
		}
		return result, http.StatusOK, nil
	case <-wait.Done():
		// The command still runs; its outcome arrives as live updates.
		return protocol.BatchResult{}, http.StatusGatewayTimeout, errors.New("rtorrent is taking long; the change continues in the background")
	}
}
