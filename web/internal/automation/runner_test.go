package automation

import (
	"context"
	"errors"
	"fmt"
	"strings"
	"sync"
	"testing"
	"time"

	"rstorrent/web/internal/engine"
)

type fakeSource struct {
	mu   sync.Mutex
	snap engine.Snapshot
}

func (f *fakeSource) Snapshot() engine.Snapshot {
	f.mu.Lock()
	defer f.mu.Unlock()
	return f.snap
}

func connected(rows ...engine.Torrent) *fakeSource {
	return &fakeSource{snap: engine.Snapshot{Rows: rows, Connection: engine.ConnectionState{Phase: engine.Connected}}}
}

type fakeExec struct {
	mu    sync.Mutex
	calls []engine.Command
	fail  error             // returned as a transport error
	fault map[string]string // per-hash faults in the report
	ran   chan struct{}
}

func (f *fakeExec) Command(_ context.Context, c engine.Command) (engine.CommandReport, error) {
	f.mu.Lock()
	defer f.mu.Unlock()
	f.calls = append(f.calls, c)
	if f.ran != nil {
		select {
		case f.ran <- struct{}{}:
		default:
		}
	}
	if f.fail != nil {
		return engine.CommandReport{}, f.fail
	}
	report := engine.CommandReport{Action: c.Action, UserID: c.UserID}
	for _, hash := range c.Hashes {
		report.Results = append(report.Results, engine.CommandResult{Hash: hash, Error: f.fault[hash]})
	}
	return report, nil
}

func (f *fakeExec) count() int {
	f.mu.Lock()
	defer f.mu.Unlock()
	return len(f.calls)
}

type memStore struct {
	saved map[string]*RuleState
	saves int
}

func (m *memStore) LoadAutomation() (map[string]*RuleState, error) {
	// Hand out a deep copy, as a file round trip would.
	out := map[string]*RuleState{}
	for name, state := range m.saved {
		out[name] = (&Memory{state: state}).clone().state
	}
	return out, nil
}

func (m *memStore) SaveAutomation(state map[string]*RuleState) error {
	m.saves++
	m.saved = map[string]*RuleState{}
	for name, s := range state {
		m.saved[name] = (&Memory{state: s}).clone().state
	}
	return nil
}

type events struct {
	mu   sync.Mutex
	list []string
}

func (e *events) record(level engine.EventLevel, hash, user, message string) {
	e.mu.Lock()
	defer e.mu.Unlock()
	e.list = append(e.list, fmt.Sprintf("%s %s %s %s", level, hash, user, message))
}

// funcRule adapts a function to Rule.
type funcRule struct {
	name string
	eval func(Input) ([]Action, error)
}

func (f funcRule) Name() string { return f.name }
func (f funcRule) Evaluate(_ context.Context, in Input) ([]Action, error) {
	return f.eval(in)
}

// stopRule stops every torrent once, keyed by hash.
func stopRule() Rule {
	return funcRule{name: "stopper", eval: func(in Input) ([]Action, error) {
		var actions []Action
		for _, row := range in.Snapshot.Rows {
			actions = append(actions, Action{
				Key: "stop/" + row.Hash, Hashes: []string{row.Hash},
				Command: &engine.Command{Action: engine.Stop}, Reason: "Stopped for the test",
			})
		}
		return actions, nil
	}}
}

type clock struct{ now time.Time }

func (c *clock) Now() time.Time          { return c.now }
func (c *clock) advance(d time.Duration) { c.now = c.now.Add(d) }

func torrent(hash string) engine.Torrent {
	t := engine.Torrent{}
	t.Hash = hash
	return t
}

func newRunner(t *testing.T, src Source, exec Executor, rec *events, store *memStore, c *clock, rules ...Rule) *Runner {
	t.Helper()
	r, err := New(src, exec, rec.record, store, Config{Now: c.Now}, rules...)
	if err != nil {
		t.Fatal(err)
	}
	return r
}

func TestNothingRunsWhileDisconnected(t *testing.T) {
	src := &fakeSource{snap: engine.Snapshot{Rows: []engine.Torrent{torrent("A")}}}
	exec, store, rec, c := &fakeExec{}, &memStore{}, &events{}, &clock{time.Unix(1000, 0)}
	r := newRunner(t, src, exec, rec, store, c, stopRule())
	if out := r.Tick(context.Background()); len(out) != 0 || exec.count() != 0 {
		t.Fatalf("ran while disconnected: %v", out)
	}
	if _, err := r.DryRun(context.Background()); !errors.Is(err, engine.ErrDisconnected) {
		t.Fatalf("dry run while disconnected: %v", err)
	}
}

func TestActionsRunOnceAndSurviveRestart(t *testing.T) {
	src := connected(torrent("A"), torrent("B"))
	exec, store, rec, c := &fakeExec{}, &memStore{}, &events{}, &clock{time.Unix(1000, 0)}
	r := newRunner(t, src, exec, rec, store, c, stopRule())

	out := r.Tick(context.Background())
	if len(out) != 2 || !out[0].Ran || !out[1].Ran || exec.count() != 2 {
		t.Fatalf("first tick: %+v, %d calls", out, exec.count())
	}
	for _, call := range exec.calls {
		if call.UserID != User || call.Action != engine.Stop || len(call.Hashes) != 1 {
			t.Fatalf("command %+v", call)
		}
	}
	if len(rec.list) != 2 || !strings.Contains(rec.list[0], "info A automation Automation (stopper): Stopped for the test") {
		t.Fatalf("events %q", rec.list)
	}
	if store.saves != 1 || store.saved["stopper"].Fired["stop/A"] != 1000 {
		t.Fatalf("saved %+v after %d saves", store.saved, store.saves)
	}

	// Again, and after a server restart: nothing repeats.
	r.Tick(context.Background())
	restarted := newRunner(t, src, exec, rec, store, c, stopRule())
	c.advance(time.Hour)
	if out := restarted.Tick(context.Background()); len(out) != 0 || exec.count() != 2 {
		t.Fatalf("repeated after restart: %+v", out)
	}
}

func TestFailuresRetryWithBackoff(t *testing.T) {
	src := connected(torrent("A"))
	exec, store, rec, c := &fakeExec{fail: errors.New("rtorrent is disconnected")}, &memStore{}, &events{}, &clock{time.Unix(1000, 0)}
	r := newRunner(t, src, exec, rec, store, c, stopRule())

	out := r.Tick(context.Background())
	if len(out) != 1 || out[0].Ran || out[0].Err == nil {
		t.Fatalf("expected a failure: %+v", out)
	}
	if len(rec.list) != 1 || !strings.HasPrefix(rec.list[0], "warn A automation Automation (stopper) couldn't act: rtorrent is disconnected") {
		t.Fatalf("events %q", rec.list)
	}
	// Held for a minute, then twice as long.
	c.advance(30 * time.Second)
	r.Tick(context.Background())
	if exec.count() != 1 {
		t.Fatalf("retried too soon: %d calls", exec.count())
	}
	c.advance(31 * time.Second)
	r.Tick(context.Background())
	if exec.count() != 2 {
		t.Fatalf("didn't retry after a minute: %d calls", exec.count())
	}
	c.advance(90 * time.Second)
	r.Tick(context.Background())
	if exec.count() != 2 {
		t.Fatalf("second retry should wait 2 minutes: %d calls", exec.count())
	}
	if len(rec.list) != 1 {
		t.Fatalf("failure recorded more than once: %q", rec.list)
	}
	// It recovers.
	exec.fail = nil
	c.advance(31 * time.Second)
	if out := r.Tick(context.Background()); len(out) != 1 || !out[0].Ran {
		t.Fatalf("recovery: %+v", out)
	}
}

func TestPartialFaultsCountAsFailure(t *testing.T) {
	src := connected(torrent("A"))
	exec := &fakeExec{fault: map[string]string{"A": "Could not find info-hash."}}
	store, rec, c := &memStore{}, &events{}, &clock{time.Unix(1000, 0)}
	r := newRunner(t, src, exec, rec, store, c, stopRule())
	out := r.Tick(context.Background())
	if len(out) != 1 || out[0].Ran || out[0].Err == nil || !strings.Contains(out[0].Err.Error(), "Could not find info-hash.") {
		t.Fatalf("outcome %+v", out)
	}
	if _, fired := store.saved["stopper"]; fired && len(store.saved["stopper"].Fired) > 0 {
		t.Fatal("a failed action was marked as fired")
	}
}

func TestStartsWaitForTheQueueLease(t *testing.T) {
	src := connected(torrent("A"))
	starter := funcRule{name: "starter", eval: func(in Input) ([]Action, error) {
		return []Action{{Key: "start/A", Hashes: []string{"A"}, Command: &engine.Command{Action: engine.Start}, Starts: true, Reason: "Started"}}, nil
	}}
	exec, store, rec, c := &fakeExec{}, &memStore{}, &events{}, &clock{time.Unix(1000, 0)}
	r := newRunner(t, src, exec, rec, store, c, starter)

	src.snap.Queue = engine.QueueState{Config: engine.QueueConfig{Enabled: true}, Owner: "desktop:laptop"}
	out := r.Tick(context.Background())
	if len(out) != 1 || out[0].Ran || out[0].Blocked != "the queue is managed by desktop:laptop" || exec.count() != 0 {
		t.Fatalf("should wait for the lease: %+v", out)
	}
	planned, _ := r.DryRun(context.Background())
	if len(planned) != 1 || planned[0].Blocked == "" {
		t.Fatalf("dry run should show the block: %+v", planned)
	}
	src.snap.Queue.Enforcing = true
	if out := r.Tick(context.Background()); len(out) != 1 || !out[0].Ran {
		t.Fatalf("should start once this server holds the lease: %+v", out)
	}
}

func TestDryRunChangesNothing(t *testing.T) {
	src := connected(torrent("A"))
	counter := funcRule{name: "counter", eval: func(in Input) ([]Action, error) {
		var n int
		in.Memory.Get("evaluations", &n)
		if err := in.Memory.Set("evaluations", n+1); err != nil {
			return nil, err
		}
		return []Action{{Key: "stop/A", Hashes: []string{"A"}, Command: &engine.Command{Action: engine.Stop}, Reason: fmt.Sprintf("Evaluation %d", n+1)}}, nil
	}}
	exec, store, rec, c := &fakeExec{}, &memStore{}, &events{}, &clock{time.Unix(1000, 0)}
	r := newRunner(t, src, exec, rec, store, c, counter)

	for range 2 {
		planned, err := r.DryRun(context.Background())
		if err != nil || len(planned) != 1 || planned[0].Reason != "Evaluation 1" || planned[0].Blocked != "" {
			t.Fatalf("dry run: %+v %v", planned, err)
		}
	}
	if exec.count() != 0 || store.saves != 0 || len(rec.list) != 0 {
		t.Fatalf("dry run had effects: %d calls, %d saves, %q", exec.count(), store.saves, rec.list)
	}
	// The real tick sees a fresh memory and then persists it.
	if out := r.Tick(context.Background()); len(out) != 1 || out[0].Reason != "Evaluation 1" {
		t.Fatalf("tick after dry runs: %+v", out)
	}
	var n int
	if !(&Memory{state: store.saved["counter"]}).Get("evaluations", &n) || n != 1 {
		t.Fatalf("memory not saved: %+v", store.saved["counter"])
	}
	// Already done: the dry run no longer lists it.
	if planned, _ := r.DryRun(context.Background()); len(planned) != 0 {
		t.Fatalf("fired action still planned: %+v", planned)
	}
}

func TestEffectsAndValidation(t *testing.T) {
	src := connected()
	var moved []string
	rule := funcRule{name: "mover", eval: func(in Input) ([]Action, error) {
		return []Action{
			{Key: "move/A", Hashes: []string{"A"}, Effect: func(context.Context) error { moved = append(moved, "A"); return nil }, Reason: "Moved"},
			{Key: "", Hashes: []string{"B"}, Effect: func(context.Context) error { return nil }},
			{Key: "both", Command: &engine.Command{Action: engine.Stop}, Effect: func(context.Context) error { return nil }},
		}, nil
	}}
	exec, store, rec, c := &fakeExec{}, &memStore{}, &events{}, &clock{time.Unix(1000, 0)}
	r := newRunner(t, src, exec, rec, store, c, rule)
	out := r.Tick(context.Background())
	if len(out) != 3 || !out[0].Ran || out[1].Err == nil || out[2].Err == nil || len(moved) != 1 || exec.count() != 0 {
		t.Fatalf("outcomes %+v, moved %v", out, moved)
	}
}

func TestFiredKeysAreForgottenAfterRetain(t *testing.T) {
	src := connected(torrent("A"))
	exec, store, rec, c := &fakeExec{}, &memStore{}, &events{}, &clock{time.Unix(1000, 0)}
	r, err := New(src, exec, rec.record, store, Config{Now: c.Now, Retain: time.Hour}, stopRule())
	if err != nil {
		t.Fatal(err)
	}
	r.Tick(context.Background())
	c.advance(2 * time.Hour)
	if out := r.Tick(context.Background()); len(out) != 1 || !out[0].Ran || exec.count() != 2 {
		t.Fatalf("an expired key should allow the action again: %+v", out)
	}
}

func TestRuleNamesMustBeUnique(t *testing.T) {
	for _, rules := range [][]Rule{{stopRule(), stopRule()}, {funcRule{name: ""}}, {funcRule{name: "a/b"}}} {
		if _, err := New(connected(), &fakeExec{}, nil, &memStore{}, Config{}, rules...); err == nil {
			t.Fatalf("accepted rules %v", rules)
		}
	}
}

func TestRunEvaluatesOnNudges(t *testing.T) {
	src := connected()
	exec := &fakeExec{ran: make(chan struct{}, 1)}
	rule := funcRule{name: "late", eval: func(in Input) ([]Action, error) {
		var actions []Action
		for _, row := range in.Snapshot.Rows {
			actions = append(actions, Action{Key: row.Hash, Hashes: []string{row.Hash}, Command: &engine.Command{Action: engine.Stop}, Reason: "Stopped"})
		}
		return actions, nil
	}}
	r, err := New(src, exec, nil, &memStore{}, Config{Interval: time.Hour, MinGap: 10 * time.Millisecond}, rule)
	if err != nil {
		t.Fatal(err)
	}
	ctx, cancel := context.WithCancel(context.Background())
	done := make(chan struct{})
	go func() { r.Run(ctx); close(done) }()
	defer func() { cancel(); <-done }()

	// The first tick found nothing; a torrent appears and a nudge acts on it.
	time.Sleep(20 * time.Millisecond)
	src.mu.Lock()
	src.snap.Rows = []engine.Torrent{torrent("A")}
	src.mu.Unlock()
	r.Nudge()
	r.Nudge() // coalesces
	select {
	case <-exec.ran:
	case <-time.After(2 * time.Second):
		t.Fatal("a nudge didn't trigger an evaluation")
	}
}

// BenchmarkTick50k is one evaluation over 50k torrents with a rule that
// reads every row, as share limits will.
func BenchmarkTick50k(b *testing.B) {
	rows := make([]engine.Torrent, 50_000)
	for i := range rows {
		rows[i].Hash = fmt.Sprintf("%040X", i)
		rows[i].UpTotal = uint64(i)
	}
	src := connected(rows...)
	scan := funcRule{name: "scan", eval: func(in Input) ([]Action, error) {
		var total uint64
		for i := range in.Snapshot.Rows {
			total += in.Snapshot.Rows[i].UpTotal
		}
		_ = total
		return nil, nil
	}}
	c := &clock{time.Unix(1000, 0)}
	r, err := New(src, &fakeExec{}, nil, &memStore{}, Config{Now: c.Now}, scan)
	if err != nil {
		b.Fatal(err)
	}
	b.ResetTimer()
	for range b.N {
		r.Tick(context.Background())
	}
}
