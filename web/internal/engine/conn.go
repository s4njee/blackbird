package engine

import (
	"context"
	"errors"
	"fmt"
	"slices"
	"time"

	"blackbird/web/internal/rpc"
)

type ConnectionPhase string

const (
	Disconnected ConnectionPhase = "disconnected"
	Connecting   ConnectionPhase = "connecting"
	Connected    ConnectionPhase = "connected"
	Reconnecting ConnectionPhase = "reconnecting"
)

type ConnectionState struct {
	Phase   ConnectionPhase
	Daemon  rpc.DaemonInfo
	Stale   bool
	Attempt uint32
	RetryIn time.Duration
	RetryAt time.Time
	Error   string
}

func (e *Engine) Connection() ConnectionState {
	e.mu.RLock()
	defer e.mu.RUnlock()
	return e.connection
}

// Run maintains a connection until ctx is canceled. A new session refreshes
// the full inventory and metadata before accepting commands.
func (e *Engine) Run(ctx context.Context) error {
	e.mu.Lock()
	if e.running {
		e.mu.Unlock()
		return errors.New("torrent engine is already running")
	}
	e.running = true
	e.mu.Unlock()
	defer func() {
		e.setDisconnected(ConnectionState{Phase: Disconnected})
		if err := e.events.close(); err != nil {
			e.config.Logger.Error("close rtorrent event log", "error", err)
		}
		e.mu.Lock()
		e.running = false
		e.mu.Unlock()
	}()
	if e.config.PersistEvents {
		if err := e.events.open(); err != nil {
			return fmt.Errorf("open rtorrent event log: %w", err)
		}
	}
	e.setDisconnected(ConnectionState{Phase: Connecting})
	var attempt uint32
	for ctx.Err() == nil {
		client, err := e.dial(ctx)
		if err == nil {
			now := time.Now()
			session := scheduler{
				engine: e, client: client, logFaults: make(map[string]string), sessionStart: now, windowStart: now,
			}
			err = session.resync(ctx)
			if err == nil {
				attempt = 0
				err = session.run(ctx)
				if ctx.Err() != nil {
					release, cancel := context.WithTimeout(context.WithoutCancel(ctx), time.Second)
					_ = session.relinquishQueueLease(release) // it expires if the daemon is gone
					cancel()
				}
			}
		}
		if ctx.Err() != nil {
			return ctx.Err()
		}
		attempt++
		delay := reconnectDelay(attempt)
		state := ConnectionState{Phase: Reconnecting, Attempt: attempt, RetryIn: delay, RetryAt: time.Now().Add(delay)}
		if err != nil {
			state.Error = err.Error()
		}
		e.config.Logger.Warn("rtorrent connection interrupted", "attempt", attempt, "retry_in", delay, "error", err)
		e.setDisconnected(state)
		timer := time.NewTimer(max(0, time.Until(state.RetryAt)))
		select {
		case <-ctx.Done():
			timer.Stop()
		case <-timer.C:
		}
	}
	return ctx.Err()
}

func reconnectDelay(attempt uint32) time.Duration {
	return min(30*time.Second, time.Second<<min(max(1, attempt)-1, 5))
}

func (e *Engine) setDisconnected(state ConnectionState) {
	e.mu.Lock()
	state.Stale = e.modelLoaded
	state.Daemon = e.connection.Daemon
	e.connection = state
	queued := e.commands
	e.commands = nil
	e.mu.Unlock()
	e.publish(Update{Connection: &state})
	e.rejectCommands(queued, ErrDisconnected)
}

func (s *scheduler) resync(ctx context.Context) error {
	if err := s.setupActive(ctx); err != nil {
		return err
	}
	slim, err := s.fetchFull(ctx)
	if err != nil {
		return fmt.Errorf("resync torrent list: %w", err)
	}
	static, err := s.fetchStatic(ctx, len(slim), nil)
	if err != nil {
		return fmt.Errorf("resync torrent metadata: %w", err)
	}
	if err := ctx.Err(); err != nil {
		return err
	}
	s.engine.applyResync(slim, static, s.client.Info())
	return nil
}

func (e *Engine) applyResync(slim []SlimRow, static []StaticRow, daemon rpc.DaemonInfo) {
	now := time.Now()
	state := ConnectionState{Phase: Connected, Daemon: daemon}
	e.mu.Lock()
	delta := e.store.applySlimAt(slim, Full, now)
	metadata := e.store.applyStaticAt(static, now)
	delta = mergeResyncDelta(delta, metadata)
	e.initializeModel(&delta)
	e.connection = state
	e.mu.Unlock()
	e.publish(Update{Connection: &state, Delta: delta})
}

func (e *Engine) initializeModel(delta *Delta) {
	if e.modelLoaded {
		return
	}
	e.modelLoaded = true
	delta.events = slices.DeleteFunc(delta.events, func(event Event) bool { return event.Kind == EventAdded })
	e.events.pruneTorrents(e.store)
}

func mergeResyncDelta(delta, metadata Delta) Delta {
	delta.events = append(delta.events, metadata.events...)
	if len(delta.Added)+len(delta.Changed) == 0 {
		delta.Changed = metadata.Changed
		return delta
	}
	positions := make(map[ID]int, len(delta.Added)+len(delta.Changed))
	for _, row := range delta.Added {
		positions[row.ID] = -1 // Added rows already publish every field.
	}
	for i, row := range delta.Changed {
		positions[row.ID] = i
	}
	for _, row := range metadata.Changed {
		if index, ok := positions[row.ID]; !ok {
			positions[row.ID] = len(delta.Changed)
			delta.Changed = append(delta.Changed, row)
		} else if index >= 0 {
			delta.Changed[index].Mask |= row.Mask
		}
	}
	return delta
}
