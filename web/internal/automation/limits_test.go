package automation

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"strings"
	"testing"
	"time"

	"rstorrent/web/internal/engine"
	"rstorrent/web/protocol"
)

const (
	hashA = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"
	hashB = "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB"
	gib   = 1 << 30
)

var start = time.Unix(1_800_000_000, 0)

// seeding is a started, complete torrent of 1 GiB that finished at start
// and has uploaded up bytes.
func seeding(hash, label string, up uint64, limits string) engine.Torrent {
	t := engine.Torrent{Completed: gib, UpTotal: up}
	t.Hash, t.Label, t.Size, t.FinishedAt, t.AddedAt, t.Limits = hash, label, gib, start.Unix(), start.Unix()-3600, limits
	t.Flags = engine.Started | engine.Complete | engine.HasStatic
	return t
}

func ratio(v float64) *float64 { return &v }
func mins(v int64) *int64      { return &v }
func act(v string) *string     { return &v }

// limitsHarness runs the share-limits rule through a real runner with a
// fake clock, a fake engine and a store that survives "restarts".
type limitsHarness struct {
	t        *testing.T
	now      time.Time
	source   *fakeSource
	exec     *fakeExec
	store    *memStore
	events   *events
	settings LimitSettings
	group    RatioGroup
	groupErr error
	removed  []string
	runner   *Runner
}

func newLimits(t *testing.T, rows ...engine.Torrent) *limitsHarness {
	h := &limitsHarness{t: t, now: start, source: connected(rows...), exec: &fakeExec{}, store: &memStore{}, events: &events{}}
	h.restart()
	return h
}

func (h *limitsHarness) restart() {
	rule := &ShareLimits{
		Settings: func() LimitSettings { return h.settings },
		Group: func(context.Context) (RatioGroup, error) {
			return h.group, h.groupErr
		},
		RemoveData: func(_ context.Context, hash string) error {
			h.removed = append(h.removed, hash)
			return nil
		},
	}
	runner, err := New(h.source, h.exec, h.events.record, h.store, Config{Now: func() time.Time { return h.now }}, rule)
	if err != nil {
		h.t.Fatal(err)
	}
	h.runner = runner
}

func (h *limitsHarness) rows(rows ...engine.Torrent) {
	h.source.mu.Lock()
	h.source.snap.Rows = rows
	h.source.mu.Unlock()
}

// tick advances the clock and returns the commands run on this tick, as "action hash".
func (h *limitsHarness) tick(advance time.Duration) []string {
	h.t.Helper()
	h.now = h.now.Add(advance)
	before := h.exec.count()
	for _, outcome := range h.runner.Tick(context.Background()) {
		if outcome.Err != nil {
			h.t.Fatalf("%s: %v", outcome.Key, outcome.Err)
		}
	}
	h.exec.mu.Lock()
	defer h.exec.mu.Unlock()
	var out []string
	for _, c := range h.exec.calls[before:] {
		out = append(out, string(c.Action)+" "+c.Hashes[0][:1])
	}
	return out
}

func same(t *testing.T, got []string, want ...string) {
	t.Helper()
	if strings.Join(got, ", ") != strings.Join(want, ", ") {
		t.Fatalf("ran %q, want %q", got, want)
	}
}

func TestEachLevelSetsTheRatio(t *testing.T) {
	// A: torrent ratio 1.5 (uploaded 2 GiB, so reached). B: label "tv" at 3.0 (not reached).
	h := newLimits(t, seeding(hashA, "tv", 2*gib, `{"ratio":1.5}`), seeding(hashB, "tv", 2*gib, ""))
	h.settings.Labels = map[string]protocol.ShareLimits{"tv": {Ratio: ratio(3)}}
	same(t, h.tick(time.Second), "stop A")
	// The label limit lowered to 2.0 is reached by B; A doesn't repeat.
	h.settings.Labels["tv"] = protocol.ShareLimits{Ratio: ratio(2)}
	same(t, h.tick(time.Second), "stop B")
	same(t, h.tick(time.Second))
	h.events.mu.Lock()
	defer h.events.mu.Unlock()
	if !strings.Contains(strings.Join(h.events.list, "\n"), `Share limit reached: ratio 2.00 ≥ 2.00 (label "tv"); stopped.`) {
		t.Fatalf("event log %q", h.events.list)
	}
}

func TestTorrentLevelNoLimitOverridesTheLabel(t *testing.T) {
	h := newLimits(t, seeding(hashA, "tv", 5*gib, `{"ratio":-1}`))
	h.settings.Labels = map[string]protocol.ShareLimits{"tv": {Ratio: ratio(1), SeedingMinutes: mins(60)}}
	same(t, h.tick(time.Second))
	// The label's seeding time still applies: -1 only cleared the ratio.
	same(t, h.tick(time.Hour), "stop A")
}

func TestGlobalRatioIsRtorrentsUnlessTheServerHoldsTheTorrent(t *testing.T) {
	h := newLimits(t, seeding(hashA, "", 3*gib, ""), seeding(hashB, "", 3*gib, ""))
	h.group = RatioGroup{Enabled: true, MinPercent: 200, MaxPercent: 300, UploadBytes: 20 << 20}
	// Nothing for the server to do: rtorrent's group stops both.
	same(t, h.tick(time.Second))
	// A global remove action needs the server: it takes both over, then removes them.
	h.settings.Global.Action = act(LimitRemove)
	same(t, h.tick(time.Second), "hold-from-ratio-group A", "remove A", "hold-from-ratio-group B", "remove B")
	// With the group off there is no global ratio.
	h = newLimits(t, seeding(hashA, "", 3*gib, ""))
	h.settings.Global.Action = act(LimitRemove)
	same(t, h.tick(time.Second))
	// An unreadable group leaves the global ratio alone.
	h.groupErr = errors.New("disconnected")
	same(t, h.tick(time.Second))
}

func TestSeedingAndInactiveTime(t *testing.T) {
	a := seeding(hashA, "", 0, "")
	b := seeding(hashB, "", 0, "")
	h := newLimits(t, a, b)
	h.settings.Global = protocol.ShareLimits{SeedingMinutes: mins(24 * 60), InactiveMinutes: mins(30)}
	b.UpRate = 1000 // B keeps uploading
	h.rows(a, b)
	same(t, h.tick(time.Second))
	// After 30 minutes A has been idle since the server first saw it.
	same(t, h.tick(30*time.Minute), "stop A")
	a.Flags &^= engine.Started
	h.rows(a, b)
	// B is never idle, but a day of seeding stops it.
	same(t, h.tick(23*time.Hour+30*time.Minute), "stop B")
}

func TestEachAction(t *testing.T) {
	h := newLimits(t, seeding(hashA, "", 2*gib, `{"ratio":1,"action":"remove_data"}`), seeding(hashB, "", 2*gib, `{"ratio":1,"action":"remove"}`))
	same(t, h.tick(time.Second), "remove B")
	if strings.Join(h.removed, ",") != hashA {
		t.Fatalf("removed with data %v", h.removed)
	}
	h.events.mu.Lock()
	defer h.events.mu.Unlock()
	log := strings.Join(h.events.list, "\n")
	if !strings.Contains(log, "removed with its data") || !strings.Contains(log, "removed, data kept") {
		t.Fatalf("event log %q", h.events.list)
	}
}

func TestMinimumSeedingTimeGuardsEveryLimit(t *testing.T) {
	h := newLimits(t, seeding(hashA, "", 5*gib, `{"ratio":1,"inactiveMinutes":1}`))
	h.group = RatioGroup{Enabled: true, MinPercent: 100}
	h.settings.MinimumSeedingMinutes = 3 * 24 * 60
	// Held from rtorrent's group at once (it would stop it at ratio 1), but nothing acts for three days.
	same(t, h.tick(time.Second), "hold-from-ratio-group A")
	same(t, h.tick(71*time.Hour))
	same(t, h.tick(time.Hour+time.Minute), "stop A")
}

func TestRestartDoesNotRepeat(t *testing.T) {
	a := seeding(hashA, "", 2*gib, `{"ratio":1}`)
	h := newLimits(t, a)
	same(t, h.tick(time.Second), "stop A")
	// The server restarts, and the user started the torrent again: it keeps seeding.
	h.restart()
	same(t, h.tick(time.Minute))
	// Raising the limit arms it again.
	a.Limits = `{"ratio":1.5}`
	h.rows(a)
	same(t, h.tick(time.Second), "stop A")
	// So does finishing again (a recheck that found missing pieces, then completion).
	a.FinishedAt = h.now.Unix()
	h.rows(a)
	same(t, h.tick(time.Second), "stop A")
}

func TestOnlySeedingTorrentsAreConsidered(t *testing.T) {
	stopped := seeding(hashA, "", 9*gib, `{"ratio":1}`)
	stopped.Flags &^= engine.Started
	downloading := seeding(hashB, "", 9*gib, `{"ratio":1}`)
	downloading.Completed = gib / 2
	h := newLimits(t, stopped, downloading)
	same(t, h.tick(time.Second))
}

func TestLimitsParseLeniently(t *testing.T) {
	l := ParseLimits(`{"ratio":0,"seedingMinutes":90,"inactiveMinutes":-1,"action":"explode","future":true}`)
	if l.Ratio != nil || *l.SeedingMinutes != 90 || *l.InactiveMinutes != -1 || l.Action != nil {
		t.Fatalf("parsed %+v", l)
	}
	if ParseLimits("not json") != (protocol.ShareLimits{}) || EncodeLimits(protocol.ShareLimits{}) != "" {
		t.Fatal("empty forms")
	}
	if ValidLimits(protocol.ShareLimits{Ratio: ratio(0.5), Action: act("stop")}) != nil || ValidLimits(protocol.ShareLimits{SeedingMinutes: mins(0)}) == nil {
		t.Fatal("validation")
	}
}

func TestPreviewUsesUnsavedSettingsAndTheSameActivity(t *testing.T) {
	busy := seeding(hashB, "", 0, "")
	busy.UpRate = 1000
	h := newLimits(t, seeding(hashA, "", 0, ""), busy)
	rule := &ShareLimits{Settings: func() LimitSettings { return h.settings }}
	runner, err := New(h.source, h.exec, nil, h.store, Config{Now: func() time.Time { return h.now }}, rule)
	if err != nil {
		t.Fatal(err)
	}
	runner.Tick(context.Background())
	h.now = h.now.Add(2 * time.Hour)
	runner.Tick(context.Background())
	// Saved settings have no limits; an unsaved inactive limit of an hour would stop only A.
	planned, err := runner.Preview(context.Background(), rule.WithSettings(LimitSettings{Global: protocol.ShareLimits{InactiveMinutes: mins(60)}}))
	if err != nil || len(planned) != 1 || planned[0].Hashes[0] != hashA || !strings.Contains(planned[0].Reason, "inactive for 2h 00m ≥ 1h 00m (global)") {
		t.Fatalf("preview %+v %v", planned, err)
	}
	if h.exec.count() != 0 {
		t.Fatal("the preview ran something")
	}
}

func TestDryRunShowsWhatLimitsWouldDo(t *testing.T) {
	h := newLimits(t, seeding(hashA, "tv", 2*gib, ""))
	h.settings.Labels = map[string]protocol.ShareLimits{"tv": {Ratio: ratio(1.5)}}
	planned, err := h.runner.DryRun(context.Background())
	if err != nil || len(planned) != 1 || !strings.Contains(planned[0].Reason, `ratio 2.00 ≥ 1.50 (label "tv")`) {
		t.Fatalf("dry run %+v %v", planned, err)
	}
	same(t, h.tick(time.Second), "stop A")
}

// benchmarkLimits evaluates the rule over n seeding torrents, a tenth of
// them moving data and a tenth with their own limits, as one runner tick
// would, including saving the memory.
func benchmarkLimits(b *testing.B, n int) {
	rows := make([]engine.Torrent, n)
	for i := range rows {
		rows[i] = seeding(fmt.Sprintf("%040X", i), "tv", gib/2, "")
		if i%10 == 0 {
			rows[i].UpRate = 1000
		}
		if i%10 == 1 {
			rows[i].Limits = `{"ratio":3,"seedingMinutes":5256000}`
		}
	}
	store := &memStore{}
	now := start
	rule := &ShareLimits{Settings: func() LimitSettings {
		return LimitSettings{Global: protocol.ShareLimits{InactiveMinutes: mins(600)}, Labels: map[string]protocol.ShareLimits{"tv": {Ratio: ratio(2)}}}
	}}
	runner, err := New(connected(rows...), &fakeExec{}, nil, store, Config{Now: func() time.Time { return now }}, rule)
	if err != nil {
		b.Fatal(err)
	}
	runner.Tick(context.Background())
	b.ResetTimer()
	for b.Loop() {
		now = now.Add(time.Minute) // every active torrent's record changes
		runner.Tick(context.Background())
	}
	b.StopTimer()
	data, _ := json.Marshal(store.saved)
	b.ReportMetric(float64(len(data)), "state-bytes")
}

func BenchmarkShareLimits10k(b *testing.B) { benchmarkLimits(b, 10_000) }
func BenchmarkShareLimits50k(b *testing.B) { benchmarkLimits(b, 50_000) }
