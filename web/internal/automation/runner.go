// Package automation runs the server's own rules against rtorrent: share
// limits, watched folders, moves of finished downloads (plan E28.2,
// ADR-0013). Rules only propose actions; the runner decides whether they
// run, carries them out through the same command path as the REST API,
// remembers what already happened, and can report what would happen
// without doing it.
package automation

import (
	"context"
	"errors"
	"fmt"
	"log/slog"
	"strings"
	"sync"
	"time"

	"blackbird/web/internal/engine"
)

// User is the user id automation acts as, in the audit log and event log.
const User = "automation"

// Source is the engine as rules see it.
type Source interface {
	Snapshot() engine.Snapshot
}

// Executor runs engine commands with the REST API's guarantees (audit
// line, optimistic engine update, per-torrent results).
type Executor interface {
	Command(ctx context.Context, command engine.Command) (engine.CommandReport, error)
}

// Recorder adds an entry to the engine's event log.
type Recorder func(level engine.EventLevel, hash, userID, message string)

// Rule is one kind of automation. Evaluate looks at the current state and
// returns the actions it wants; it must not change rtorrent itself. It may
// read and update its own memory (in.Memory), which persists.
type Rule interface {
	Name() string
	Evaluate(ctx context.Context, in Input) ([]Action, error)
}

// Input is what a rule sees on one evaluation.
type Input struct {
	Now      time.Time
	Snapshot engine.Snapshot
	Memory   *Memory
}

// Action is one thing a rule wants done. Exactly one of Command and Effect
// is set.
type Action struct {
	// Key identifies the action for idempotency: once an action with this
	// key has succeeded it never runs again (until the key is forgotten
	// after Config.Retain). Include whatever makes a repeat legitimate,
	// such as the completion time of the torrent it acts on.
	Key string
	// Hashes are the torrents the action concerns, for the event log.
	Hashes []string
	// Command is an engine command; its UserID is set by the runner.
	Command *engine.Command
	// Effect is anything else (moving data, adding a torrent).
	Effect func(ctx context.Context) error
	// Starts is true when the action starts torrents, so the runner can
	// hold it back while another client owns the queue.
	Starts bool
	// Reason is the sentence the event log and the dry run show,
	// e.g. "Ratio 2.00 reached the label's limit of 2.00".
	Reason string
	// Level is the event log level once it has run; empty is Info.
	Level engine.EventLevel
}

// Planned is an action the runner would take now, or is holding back.
type Planned struct {
	Rule   string   `json:"rule"`
	Key    string   `json:"key"`
	Reason string   `json:"reason"`
	Hashes []string `json:"hashes"`
	// Blocked says why the action won't run yet; empty when it would run.
	Blocked string `json:"blocked,omitempty"`
}

// Outcome is what happened to one action on a tick.
type Outcome struct {
	Planned
	Ran bool
	Err error
}

// Config tunes the runner. Zero values select the defaults.
type Config struct {
	// Interval between evaluations. Default 10 s.
	Interval time.Duration
	// MinGap is the shortest time between a nudge-triggered evaluation and
	// the previous one. Default 2 s.
	MinGap time.Duration
	// Retain is how long a fired key is remembered. Default 30 days.
	Retain time.Duration
	// Now is the clock; tests replace it.
	Now    func() time.Time
	Logger *slog.Logger
}

func (c Config) withDefaults() Config {
	if c.Interval <= 0 {
		c.Interval = 10 * time.Second
	}
	if c.MinGap <= 0 {
		c.MinGap = 2 * time.Second
	}
	if c.Retain <= 0 {
		c.Retain = 30 * 24 * time.Hour
	}
	if c.Now == nil {
		c.Now = time.Now
	}
	if c.Logger == nil {
		c.Logger = slog.New(slog.DiscardHandler)
	}
	return c
}

// retry holds an action that failed until its next attempt.
type retry struct {
	next  time.Time
	delay time.Duration
}

const (
	firstRetry = time.Minute
	lastRetry  = time.Hour
)

// Runner evaluates rules and carries out their actions.
type Runner struct {
	source Source
	exec   Executor
	record Recorder
	store  Store
	cfg    Config
	rules  []Rule

	// mu serialises ticks and dry runs; state below belongs to it.
	mu      sync.Mutex
	state   map[string]*RuleState
	retries map[string]retry
	last    time.Time

	wake chan struct{}
}

// New builds a runner and loads the rules' memory from the store.
func New(source Source, exec Executor, record Recorder, store Store, cfg Config, rules ...Rule) (*Runner, error) {
	seen := map[string]bool{}
	for _, rule := range rules {
		name := rule.Name()
		if name == "" || strings.ContainsAny(name, "/ ") || seen[name] {
			return nil, fmt.Errorf("automation: rule name %q must be unique, non-empty and without spaces or slashes", name)
		}
		seen[name] = true
	}
	state, err := store.LoadAutomation()
	if err != nil {
		return nil, fmt.Errorf("automation: load state: %w", err)
	}
	if state == nil {
		state = map[string]*RuleState{}
	}
	if record == nil {
		record = func(engine.EventLevel, string, string, string) {}
	}
	return &Runner{
		source: source, exec: exec, record: record, store: store, cfg: cfg.withDefaults(), rules: rules,
		state: state, retries: map[string]retry{}, wake: make(chan struct{}, 1),
	}, nil
}

// Nudge asks for an evaluation soon, for example after an engine event or a
// settings change. It never blocks; nudges coalesce.
func (r *Runner) Nudge() {
	select {
	case r.wake <- struct{}{}:
	default:
	}
}

// Run evaluates every Interval, and after nudges no more often than MinGap,
// until ctx ends. It never blocks the engine: rules read a snapshot.
func (r *Runner) Run(ctx context.Context) {
	if len(r.rules) == 0 {
		<-ctx.Done()
		return
	}
	ticker := time.NewTicker(r.cfg.Interval)
	defer ticker.Stop()
	for {
		r.Tick(ctx)
		select {
		case <-ctx.Done():
			return
		case <-ticker.C:
		case <-r.wake:
			r.mu.Lock()
			wait := r.cfg.MinGap - r.cfg.Now().Sub(r.last)
			r.mu.Unlock()
			if wait > 0 {
				select {
				case <-ctx.Done():
					return
				case <-time.After(wait):
				}
			}
		}
	}
}

// Tick evaluates every rule once and runs the actions that are due. It
// does nothing while rtorrent is disconnected.
func (r *Runner) Tick(ctx context.Context) []Outcome {
	r.mu.Lock()
	defer r.mu.Unlock()
	now := r.cfg.Now()
	r.last = now
	if len(r.rules) == 0 {
		return nil
	}
	snapshot := r.source.Snapshot()
	if snapshot.Connection.Phase != engine.Connected {
		return nil
	}
	var outcomes []Outcome
	// Forget expired keys first, so their actions may run again now.
	dirty := r.pruneLocked(now)
	for _, rule := range r.rules {
		memory := r.memoryLocked(rule.Name())
		actions, err := rule.Evaluate(ctx, Input{Now: now, Snapshot: snapshot, Memory: memory})
		dirty = dirty || memory.dirty
		if err != nil {
			r.cfg.Logger.Warn("automation rule failed", "rule", rule.Name(), "error", err)
			continue
		}
		for _, action := range actions {
			outcome, considered := r.runLocked(ctx, rule.Name(), action, snapshot.Queue, now)
			if !considered {
				continue
			}
			if outcome.Ran {
				dirty = true
			}
			outcomes = append(outcomes, outcome)
		}
	}
	if dirty {
		if err := r.store.SaveAutomation(r.state); err != nil {
			r.cfg.Logger.Error("automation: save state", "error", err)
		}
	}
	return outcomes
}

// DryRun reports what a tick would do now, without running anything or
// changing the rules' saved memory.
func (r *Runner) DryRun(ctx context.Context) ([]Planned, error) {
	r.mu.Lock()
	defer r.mu.Unlock()
	snapshot := r.source.Snapshot()
	if snapshot.Connection.Phase != engine.Connected {
		return nil, engine.ErrDisconnected
	}
	now := r.cfg.Now()
	var planned []Planned
	for _, rule := range r.rules {
		memory := r.memoryLocked(rule.Name()).clone()
		actions, err := rule.Evaluate(ctx, Input{Now: now, Snapshot: snapshot, Memory: memory})
		if err != nil {
			return nil, fmt.Errorf("%s: %w", rule.Name(), err)
		}
		for _, action := range actions {
			p, skip := r.planLocked(rule.Name(), action, snapshot.Queue, now)
			if !skip {
				planned = append(planned, p)
			}
		}
	}
	return planned, nil
}

// Preview reports what rule would do now if it replaced the rule of the
// same name, for settings that aren't saved yet. Like DryRun it runs
// nothing and leaves the saved memory alone.
func (r *Runner) Preview(ctx context.Context, rule Rule) ([]Planned, error) {
	r.mu.Lock()
	defer r.mu.Unlock()
	snapshot := r.source.Snapshot()
	if snapshot.Connection.Phase != engine.Connected {
		return nil, engine.ErrDisconnected
	}
	now := r.cfg.Now()
	memory := r.memoryLocked(rule.Name()).clone()
	actions, err := rule.Evaluate(ctx, Input{Now: now, Snapshot: snapshot, Memory: memory})
	if err != nil {
		return nil, fmt.Errorf("%s: %w", rule.Name(), err)
	}
	planned := []Planned{}
	for _, action := range actions {
		if p, skip := r.planLocked(rule.Name(), action, snapshot.Queue, now); !skip {
			planned = append(planned, p)
		}
	}
	return planned, nil
}

// Remember stores a value in a rule's memory from outside an evaluation,
// for example a torrent the add path handed to the rule.
func (r *Runner) Remember(rule, key string, value any) error {
	r.mu.Lock()
	defer r.mu.Unlock()
	return r.rememberLocked(rule, key, value)
}

type effectRunnerKey struct{}

// RememberContext also accepts a synchronous Effect's context, whose runner already owns the lock.
func (r *Runner) RememberContext(ctx context.Context, rule, key string, value any) error {
	if owner, _ := ctx.Value(effectRunnerKey{}).(*Runner); owner == r {
		return r.rememberLocked(rule, key, value)
	}
	return r.Remember(rule, key, value)
}

func (r *Runner) rememberLocked(rule, key string, value any) error {
	memory := r.memoryLocked(rule)
	if err := memory.Set(key, value); err != nil {
		return err
	}
	return r.store.SaveAutomation(r.state)
}

func (r *Runner) memoryLocked(rule string) *Memory {
	state := r.state[rule]
	if state == nil {
		state = &RuleState{}
		r.state[rule] = state
	}
	return &Memory{state: state}
}

func firedKey(rule, key string) string { return rule + "/" + key }

// planLocked decides whether an action runs now. skip is true for actions
// that already ran or are waiting to retry; they aren't reported.
func (r *Runner) planLocked(rule string, action Action, queue engine.QueueState, now time.Time) (Planned, bool) {
	p := Planned{Rule: rule, Key: action.Key, Reason: action.Reason, Hashes: action.Hashes}
	if p.Hashes == nil {
		p.Hashes = []string{}
	}
	if _, done := r.state[rule].Fired[action.Key]; done {
		return p, true
	}
	if retry, waiting := r.retries[firedKey(rule, action.Key)]; waiting && now.Before(retry.next) {
		return p, true
	}
	if action.Starts && queue.Config.Enabled && !queue.Enforcing {
		owner := queue.Owner
		if owner == "" {
			owner = "another client"
		}
		p.Blocked = "the queue is managed by " + owner
	}
	return p, false
}

// runLocked carries out one action if it is due. considered is false for
// actions that already ran or are waiting to retry; ticks don't report them.
func (r *Runner) runLocked(ctx context.Context, rule string, action Action, queue engine.QueueState, now time.Time) (outcome Outcome, considered bool) {
	p, skip := r.planLocked(rule, action, queue, now)
	outcome = Outcome{Planned: p}
	if skip {
		return outcome, false
	}
	if p.Blocked != "" {
		return outcome, true
	}
	if err := validate(action); err != nil {
		r.cfg.Logger.Error("automation: invalid action", "rule", rule, "key", action.Key, "error", err)
		outcome.Err = err
		return outcome, true
	}
	err := r.execute(ctx, action)
	id := firedKey(rule, action.Key)
	if err != nil {
		outcome.Err = err
		previous, failedBefore := r.retries[id]
		delay := firstRetry
		if failedBefore {
			delay = min(previous.delay*2, lastRetry)
		} else {
			// Say so once; retries stay in the server log.
			r.recordAll(engine.Warn, action, fmt.Sprintf("Automation (%s) couldn't act: %s. It will try again.", rule, err))
		}
		r.retries[id] = retry{next: now.Add(delay), delay: delay}
		r.cfg.Logger.Warn("automation action failed", "rule", rule, "key", action.Key, "retry_in", delay, "error", err)
		return outcome, true
	}
	delete(r.retries, id)
	state := r.state[rule]
	if state.Fired == nil {
		state.Fired = map[string]int64{}
	}
	state.Fired[action.Key] = now.Unix()
	outcome.Ran = true
	level := action.Level
	if level == "" {
		level = engine.Info
	}
	r.recordAll(level, action, fmt.Sprintf("Automation (%s): %s", rule, action.Reason))
	r.cfg.Logger.Info("automation action", "rule", rule, "key", action.Key, "count", len(action.Hashes), "reason", action.Reason)
	return outcome, true
}

func validate(action Action) error {
	switch {
	case action.Key == "":
		return errors.New("the action has no key")
	case (action.Command == nil) == (action.Effect == nil):
		return errors.New("the action needs exactly one of a command and an effect")
	}
	return nil
}

func (r *Runner) execute(ctx context.Context, action Action) error {
	if action.Effect != nil {
		return action.Effect(context.WithValue(ctx, effectRunnerKey{}, r))
	}
	command := *action.Command
	command.UserID = User
	if len(command.Hashes) == 0 {
		command.Hashes = action.Hashes
	}
	report, err := r.exec.Command(ctx, command)
	if err != nil {
		return err
	}
	var faults []string
	for _, result := range report.Results {
		if result.Error != "" {
			faults = append(faults, result.Error)
		}
	}
	if len(faults) > 0 {
		more := ""
		if len(faults) > 1 {
			more = fmt.Sprintf(" (and %d more)", len(faults)-1)
		}
		return fmt.Errorf("%s%s", faults[0], more)
	}
	return nil
}

func (r *Runner) recordAll(level engine.EventLevel, action Action, message string) {
	if len(action.Hashes) == 0 {
		r.record(level, "", User, message)
		return
	}
	for _, hash := range action.Hashes {
		r.record(level, hash, User, message)
	}
}

// pruneLocked forgets fired keys older than Retain.
func (r *Runner) pruneLocked(now time.Time) bool {
	cutoff := now.Add(-r.cfg.Retain).Unix()
	pruned := false
	for _, state := range r.state {
		for key, at := range state.Fired {
			if at < cutoff {
				delete(state.Fired, key)
				pruned = true
			}
		}
	}
	return pruned
}
