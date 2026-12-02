package automation

import (
	"context"
	"strings"
	"testing"
	"time"

	"blackbird/web/internal/engine"
)

func TestIncompleteMovesAreReported(t *testing.T) {
	now := start
	downloading := seeding(hashA, "", 0, "")
	downloading.Completed, downloading.Directory = gib/2, "/dl/incomplete"
	stuck := seeding(hashB, "", 0, "")
	stuck.Directory = "/dl/incomplete"
	source := connected(downloading, stuck)
	store, log := &memStore{}, &events{}
	failed := ""
	rule := IncompleteMoves{MoveError: func(_ context.Context, hash string) (string, error) { return failed, nil }}
	runner, err := New(source, &fakeExec{}, log.record, store, Config{Now: func() time.Time { return now }}, rule)
	if err != nil {
		t.Fatal(err)
	}
	for _, hash := range []string{hashA, hashB, "CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC"} {
		runner.Remember(IncompleteRule, PendingKey(hash), PendingMove{Incomplete: "/dl/incomplete", Final: "/dl/tv", Added: now.Unix()})
	}
	tick := func(advance time.Duration) []string {
		now = now.Add(advance)
		var reasons []string
		for _, o := range runner.Tick(context.Background()) {
			reasons = append(reasons, o.Hashes[0][:1]+": "+o.Reason)
		}
		return reasons
	}
	if got := tick(time.Second); len(got) != 0 {
		t.Fatalf("nothing to say yet: %q", got)
	}
	// A finishes and rtorrent moves it.
	downloading.Completed, downloading.Directory = gib, "/dl/tv"
	source.mu.Lock()
	source.snap.Rows = []engine.Torrent{downloading, stuck}
	source.mu.Unlock()
	if got := tick(time.Second); len(got) != 1 || got[0] != "A: Finished in the incomplete folder; rtorrent moved it to /dl/tv." {
		t.Fatalf("after the move: %q", got)
	}
	// B finished but stays: after the grace period, a warning with rtorrent's error.
	failed = "/dl/tv"
	if got := tick(time.Minute); len(got) != 0 {
		t.Fatalf("within the grace period: %q", got)
	}
	planned, _ := runner.DryRun(context.Background())
	if len(planned) != 0 {
		t.Fatalf("dry run %+v", planned)
	}
	got := tick(5 * time.Minute)
	if len(got) != 1 || !strings.Contains(got[0], "B: Finished, but it is still in the incomplete folder /dl/incomplete: rtorrent couldn't move it") {
		t.Fatalf("stuck: %q", got)
	}
	log.mu.Lock()
	warned := strings.Contains(strings.Join(log.list, "\n"), "warn "+hashB)
	log.mu.Unlock()
	if !warned {
		t.Fatalf("the stuck torrent should be a warning: %q", log.list)
	}
	// Nothing repeats, and the torrent the engine never showed is forgotten.
	if got := tick(time.Hour); len(got) != 0 {
		t.Fatalf("repeated: %q", got)
	}
	if keys := (&Memory{state: store.saved[IncompleteRule]}).Keys(); len(keys) != 0 {
		t.Fatalf("memory left: %v", keys)
	}
}
