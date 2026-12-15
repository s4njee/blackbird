package engine

import (
	"fmt"
	"slices"
	"testing"
	"time"

	"blackbird/web/internal/rpc"
)

func queueAt(position uint32) OptionalUint32 {
	return OptionalUint32{Value: position, Valid: true}
}

func TestQueueRepairOrder(t *testing.T) {
	entries := []queueEntry{
		{hash: "D", added: 11},
		{hash: "A", position: queueAt(2), added: 20},
		{hash: "C", position: queueAt(2), added: 10},
		{hash: "B", added: 10},
	}
	if changes := repairQueuePositions(entries); !slices.Equal(changes, []queuePosition{{"C", 1}, {"B", 3}, {"D", 4}}) {
		t.Fatalf("repair: %+v", changes)
	}
	if extra := repairQueuePositions(entries); len(extra) != 0 {
		t.Fatalf("dense order needed repair: %+v", extra)
	}
}

func TestQueueSeparateLimitsSlowGraceAndForce(t *testing.T) {
	const running = Started | Transferring
	entries := []queueEntry{
		{hash: "A", flags: running, position: queueAt(1)},
		{hash: "B", flags: Queued, position: queueAt(2)},
		{hash: "C", flags: running, position: queueAt(3), rate: 10_000},
		{hash: "D", flags: running | Forced, position: queueAt(4), rate: 10_000},
		{hash: "E", flags: running | Complete, position: queueAt(5), rate: 20_000},
		{hash: "F", flags: Queued | Complete, position: queueAt(6)},
		{hash: "G", flags: running | Complete, position: queueAt(7), rate: 20_000},
		{hash: "H", flags: PausedByUs, position: queueAt(8)},
	}
	q := queueRunner{}
	config := QueueConfig{Enabled: true, MaxDownloads: 1, MaxSeeds: 1, SlowKiB: 1, SlowMinutes: 1}
	now := time.Unix(1000, 0)
	for _, grace := range []time.Duration{0, 59 * time.Second} {
		start, hold := q.decide(entries, config, now.Add(grace))
		if len(start) != 0 || !slices.Equal(hold, []string{"C", "G"}) {
			t.Fatalf("before grace expiry: start %v, hold %v", start, hold)
		}
	}
	start, hold := q.decide(entries, config, now.Add(time.Minute))
	if !slices.Equal(start, []string{"B"}) || !slices.Equal(hold, []string{"C", "G"}) {
		t.Fatalf("after grace expiry: start %v, hold %v", start, hold)
	}
	entries[0].rate = 1024
	if start, _ := q.decide(entries, config, now.Add(61*time.Second)); len(start) != 0 {
		t.Fatalf("torrent still slow at threshold: %v", start)
	}
	config.MaxDownloads, config.MaxSeeds = 0, 0
	if start, hold := q.decide(entries, config, now.Add(62*time.Second)); !slices.Equal(start, []string{"B", "F"}) || len(hold) != 0 {
		t.Fatalf("unlimited: start %v, hold %v", start, hold)
	}
}

func TestQueueLeaseEnforcementAndRelease(t *testing.T) {
	e := newEngine(nil, Config{QueueOwner: "web:test"})
	e.connection.Phase = Connected
	e.applySlim([]SlimRow{{Hash: "A", Flags: Started | Transferring}, {Hash: "B", Flags: Queued}}, Full)
	e.store.ApplyStatic([]StaticRow{{Hash: "A", QueuePosition: queueAt(5)}, {Hash: "B", QueuePosition: queueAt(10)}})
	var calls []rpc.Call
	s := scheduler{engine: e, client: pollStub{batch: func(batch []rpc.Call, _ map[int]rpc.RowFunc) ([]rpc.Result, error) {
		calls = append(calls, batch...)
		return make([]rpc.Result, len(batch)), nil
	}}}
	now := time.Now()
	run := func() {
		t.Helper()
		if err := s.runQueue(t.Context(), now); err != nil {
			t.Fatal(err)
		}
	}
	lease := QueueLease{Owner: "web:test", ExpiresAt: now.Add(time.Minute)}
	e.SetQueueLease(lease)
	run()
	if len(calls) != 0 || e.QueueState().Config.Enabled {
		t.Fatal("queue must be off by default even when it holds the lease")
	}
	config := QueueConfig{Enabled: true, MaxDownloads: 1}
	e.SetQueue(config)
	for _, foreign := range []QueueLease{
		{Owner: "desktop:test", ExpiresAt: now.Add(time.Minute)},
		{Owner: "web:test", ExpiresAt: now.Add(-time.Second)},
		{},
	} {
		e.SetQueueLease(foreign)
		run()
		if state := e.QueueState(); len(calls) != 0 || state.Enforcing || state.Owner != foreign.ownerAt(now) {
			t.Fatalf("unauthorized queue state %+v or calls %+v", state, calls)
		}
	}
	e.SetQueueLease(lease)
	run()
	if len(calls) != 2 || !slices.Equal(calls[0].Params, []any{"A", queuePositionKey, "1"}) ||
		!slices.Equal(calls[1].Params, []any{"B", queuePositionKey, "2"}) || !e.QueueState().Enforcing {
		t.Fatalf("lease owner did not repair queue: %+v", calls)
	}
	if rows := e.Snapshot().Rows; rows[0].QueuePosition != queueAt(1) || rows[1].QueuePosition != queueAt(2) {
		t.Fatalf("confirmed positions: %+v", rows)
	}
	calls = nil
	run()
	if len(calls) != 0 {
		t.Fatalf("steady queue wrote again: %+v", calls)
	}
	config.Enabled = false
	e.SetQueue(config)
	run()
	if len(calls) != 2 || !slices.Equal(calls[1].Params, []any{"B", queuedKey, ""}) ||
		calls[0].Method != "d.start" || calls[0].Params[0] != "B" || e.QueueState().Enforcing {
		t.Fatalf("disabling did not release waiting torrent: %+v", calls)
	}
}

func TestQueueCountsStartingAndNotManuallyPaused(t *testing.T) {
	config := QueueConfig{Enabled: true, MaxDownloads: 2}
	entries := []queueEntry{
		{hash: "hashing", flags: Started | Hashing, position: queueAt(1)},
		{hash: "starting", flags: Started, position: queueAt(2)},
		{hash: "paused", flags: Started | PausedByUs, position: queueAt(3)},
		{hash: "waiting", flags: Queued, position: queueAt(4)},
		{hash: "external pause", flags: Started | Open, position: queueAt(5)},
	}
	q := queueRunner{starting: map[string]struct{}{"starting": {}}}
	if start, hold := q.decide(entries, config, time.Now()); len(start)+len(hold) != 0 {
		t.Fatalf("while starting: start %v, hold %v", start, hold)
	}
	entries[1].flags = Started | Complete
	if start, hold := q.decide(entries, config, time.Now()); !slices.Equal(start, []string{"waiting"}) || len(hold) != 0 {
		t.Fatalf("after completion: start %v, hold %v", start, hold)
	}
}

func TestQueueStartFailureKeepsWaiting(t *testing.T) {
	e := newEngine(nil, Config{QueueOwner: "web:test"})
	e.connection.Phase = Connected
	cfg := QueueConfig{Enabled: true, MaxDownloads: 1}
	e.SetQueue(cfg)
	e.SetQueueLease(QueueLease{Owner: "web:test", ExpiresAt: time.Now().Add(time.Minute)})
	var calls []rpc.Call
	s := scheduler{engine: e, client: pollStub{batch: func(batch []rpc.Call, _ map[int]rpc.RowFunc) ([]rpc.Result, error) {
		calls = append(calls, batch...)
		return []rpc.Result{{Fault: &rpc.Fault{Message: "start failed"}}}, nil
	}}}
	if err := s.applyQueueDecision(t.Context(), cfg, []string{"A"}, nil); err == nil ||
		len(calls) != 1 || calls[0].Method != "d.start" || !s.queue.needsFresh {
		t.Fatalf("failed start should keep the marker and require reconciliation: %v, %+v", err, calls)
	}
}

func TestQueueLeaseRevokedBetweenBatches(t *testing.T) {
	e := newEngine(nil, Config{QueueOwner: "web:test"})
	e.connection.Phase = Connected
	slim, static := make([]SlimRow, 501), make([]StaticRow, 501)
	for i := range slim {
		hash := fmt.Sprintf("Q%03d", i)
		slim[i] = SlimRow{Hash: hash}
		static[i] = StaticRow{Hash: hash}
	}
	e.applySlim(slim, Full)
	e.store.ApplyStatic(static)
	now := time.Now()
	e.SetQueue(QueueConfig{Enabled: true})
	e.SetQueueLease(QueueLease{Owner: "web:test", ExpiresAt: now.Add(time.Minute)})
	var batches []int
	s := scheduler{engine: e, client: pollStub{batch: func(calls []rpc.Call, _ map[int]rpc.RowFunc) ([]rpc.Result, error) {
		batches = append(batches, len(calls))
		e.SetQueueLease(QueueLease{Owner: "desktop:test", ExpiresAt: now.Add(time.Minute)})
		return make([]rpc.Result, len(calls)), nil
	}}}
	if err := s.runQueue(t.Context(), now); err != nil {
		t.Fatal(err)
	}
	snapshot := e.Snapshot()
	if !slices.Equal(batches, []int{500}) || snapshot.Queue.Enforcing || snapshot.Queue.Owner != "desktop:test" ||
		snapshot.Rows[499].QueuePosition != queueAt(500) || snapshot.Rows[500].QueuePosition.Valid {
		t.Fatalf("queue lease handoff: batches %v, queue %+v, final position %+v", batches, snapshot.Queue, snapshot.Rows[500].QueuePosition)
	}
}
