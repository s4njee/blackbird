package api

import (
	"context"
	"errors"
	"fmt"

	"rstorrent/web/internal/engine"
	"rstorrent/web/internal/rpc"
	"rstorrent/web/internal/settings"
)

// Move on complete (E26.1, docs/spec/automation.md): rtorrent moves
// finished downloads itself; the server installs the rule and edits its
// template.

// moveTemplate reads the template from the daemon; installed is false
// when the rule isn't there (a fresh daemon).
func (s *Server) moveTemplate(ctx context.Context) (template string, installed bool, err error) {
	client, err := s.daemon.Client(ctx)
	if err != nil {
		return "", false, s.daemon.check(err)
	}
	results, err := client.Batch(ctx, settings.MoveTemplateRead(), nil)
	if err != nil {
		return "", false, s.daemon.check(err)
	}
	for _, r := range results {
		if r.Fault != nil {
			return "", false, nil
		}
	}
	prefix, _ := results[0].Value.(string)
	suffix, _ := results[1].Value.(string)
	label, _ := results[2].Value.(int64)
	return settings.MoveTemplateOf(prefix, suffix, label != 0), true, nil
}

// ensureMoveRule installs the rule when the daemon lacks it, and carries
// over a template saved before the rule existed (the server used to keep it).
func (s *Server) ensureMoveRule(ctx context.Context) error {
	_, installed, err := s.moveTemplate(ctx)
	if err != nil || installed {
		return err
	}
	if err := s.installMoveRule(ctx); err != nil {
		return err
	}
	s.state.mu.Lock()
	legacy, _ := s.state.data.Values[settings.MoveCompleted].(string)
	s.state.mu.Unlock()
	if legacy != "" {
		if err := s.writeMoveTemplate(ctx, legacy); err != nil {
			return err
		}
	}
	s.log.Info("installed the move-on-complete rule in rtorrent", "template", legacy)
	return nil
}

func (s *Server) installMoveRule(ctx context.Context) error {
	client, err := s.daemon.Client(ctx)
	if err != nil {
		return s.daemon.check(err)
	}
	calls := settings.MoveInstall()
	results, err := client.Batch(ctx, calls, nil)
	if err != nil {
		return s.daemon.check(err)
	}
	for i, r := range results {
		// method.insert faults for names that exist already; that's expected.
		if r.Fault != nil && calls[i].Method != "method.insert" {
			return fmt.Errorf("rtorrent refused %s: %s", calls[i].Method, r.Fault.Message)
		}
	}
	return nil
}

func (s *Server) writeMoveTemplate(ctx context.Context, template string) error {
	calls, err := settings.MoveTemplateSet(template)
	if err != nil {
		return err
	}
	if err := s.bulk(ctx, calls); err != nil {
		var fault *rpc.Fault
		if errors.As(err, &fault) {
			return errors.New("rtorrent refused: " + fault.Message)
		}
		return err
	}
	s.state.mu.Lock()
	delete(s.state.data.Values, settings.MoveCompleted)
	err = s.state.saveLocked()
	s.state.mu.Unlock()
	return err
}

// setMoveTemplate is the Move completed to setting.
func (s *Server) setMoveTemplate(ctx context.Context, template string) error {
	if err := s.installMoveRule(ctx); err != nil {
		return err
	}
	return s.writeMoveTemplate(ctx, template)
}

// moveTick keeps the rule installed across daemon restarts.
func (s *Server) moveTick(ctx context.Context) {
	if s.daemon == nil || s.daemon.engine.Connection().Phase != engine.Connected {
		return
	}
	if err := s.ensureMoveRule(ctx); err != nil {
		s.log.Warn("move-on-complete rule", "error", err)
	}
}
