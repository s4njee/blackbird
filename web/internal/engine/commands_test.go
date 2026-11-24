package engine

import (
	"context"
	"errors"
	"fmt"
	"slices"
	"testing"
	"time"

	"rstorrent/web/internal/rpc"
)

func TestCommandOptimisticFaultAndAudit(t *testing.T) {
	var updates []Update
	e := newEngine(nil, Config{OnUpdate: func(update Update) { updates = append(updates, update) }})
	e.applySlim([]SlimRow{{Hash: "A", Flags: Started | Transferring | Open, DownRate: 50}, {Hash: "B", Flags: Started | Transferring | Open}}, Full)
	e.connection.Phase = Connected
	reply, err := e.QueueCommand(Command{UserID: "user-7", Action: Pause, Hashes: []string{"a", "b", "A"}})
	if err != nil {
		t.Fatal(err)
	}
	s := scheduler{engine: e, logFaults: make(map[string]string), client: pollStub{batch: func(calls []rpc.Call, _ map[int]rpc.RowFunc) ([]rpc.Result, error) {
		for _, row := range e.Snapshot().Rows {
			if !row.Flags.Has(Optimistic|PausedByUs) || row.Flags.Has(Transferring) || row.Status != Paused || row.DownRate != 0 {
				t.Fatalf("optimistic state was not published before RPC: %+v", row)
			}
		}
		if len(calls) != 6 || calls[0].Method != "d.pause" || calls[3].Params[0] != "B" {
			t.Fatalf("calls: %+v", calls)
		}
		results := make([]rpc.Result, len(calls))
		results[3].Fault = &rpc.Fault{Message: "test daemon rejected pause"}
		return results, nil
	}}}
	if err := s.drainCommands(t.Context()); err != nil {
		t.Fatal(err)
	}
	report := <-reply
	want := []CommandResult{{Hash: "A"}, {Hash: "B", Error: "test daemon rejected pause"}}
	if !slices.Equal(report.Results, want) || report.UserID != "user-7" || report.Action != Pause || report.ID == 0 || report.QueuedAt.IsZero() {
		t.Fatalf("report: %+v", report)
	}
	if _, more := <-reply; more {
		t.Fatal("reply should be closed after one report")
	}
	after := e.Snapshot().Rows
	if !after[0].Flags.Has(Optimistic) || after[1].Flags.Has(Optimistic) || after[1].Status != FetchingMetadata {
		t.Fatalf("command did not revert only the faulted torrent: %+v", after)
	}
	if len(updates) != 6 || len(updates[1].Delta.Changed) != 2 || len(updates[2].Delta.Changed) != 1 ||
		updates[3].Event == nil || updates[3].Event.Kind != EventCommandFailed || updates[3].Event.Message != want[1].Error ||
		updates[4].Event == nil || updates[4].Event.Kind != EventCommandAudit || updates[5].Command == nil ||
		updates[5].Command.UserID != report.UserID {
		t.Fatalf("expected original, optimistic, reverted, fault and audit updates: %+v", updates)
	}
	e.applySlim([]SlimRow{{Hash: "A", Flags: Started | Open | PausedByUs}}, Subset)
	if row := e.Snapshot().Rows[0]; row.Flags.Has(Optimistic) || row.Status != Paused {
		t.Fatalf("next poll did not reconcile successful command: %+v", row)
	}
	if events := e.Events("a"); len(events) != 1 || events[0].Kind != EventPaused {
		t.Fatalf("confirmed pause event: %+v", events)
	}
}

func TestCommandMulticallChunks(t *testing.T) {
	e := newEngine(nil, Config{})
	e.connection.Phase = Connected
	targets := make([]string, 503)
	for i := range targets {
		targets[i] = fmt.Sprintf("H%d", i)
	}
	reply, err := e.QueueCommand(Command{UserID: "operator", Action: Recheck, Hashes: targets})
	if err != nil {
		t.Fatal(err)
	}
	var lengths []int
	s := scheduler{engine: e, logFaults: make(map[string]string), client: pollStub{batch: func(calls []rpc.Call, _ map[int]rpc.RowFunc) ([]rpc.Result, error) {
		lengths = append(lengths, len(calls))
		results := make([]rpc.Result, len(calls))
		if len(lengths) == 2 {
			results[1].Fault = &rpc.Fault{Message: "closed torrent"}
		}
		return results, nil
	}}}
	if err := s.drainCommands(t.Context()); err != nil {
		t.Fatal(err)
	}
	report := <-reply
	if !slices.Equal(lengths, []int{500, 3}) || len(report.Results) != len(targets) {
		t.Fatalf("chunks %v, results %d", lengths, len(report.Results))
	}
	for i, result := range report.Results {
		want := ""
		if i == 501 {
			want = "closed torrent"
		}
		if result.Hash != targets[i] || result.Error != want {
			t.Fatalf("result %d: %+v", i, result)
		}
	}
}

func TestCommandWakesBeforeNextPoll(t *testing.T) {
	ctx, cancel := context.WithCancel(t.Context())
	defer cancel()
	firstPoll := make(chan struct{}, 1)
	followUp := make(chan struct{}, 1)
	var wireOrder []string
	mock := pollStub{
		batch: func(calls []rpc.Call, _ map[int]rpc.RowFunc) ([]rpc.Result, error) {
			wireOrder = append(wireOrder, calls[0].Method)
			return make([]rpc.Result, len(calls)), nil
		},
		read: func(request rpc.RowRequest, _ rpc.RowFunc) (int, error) {
			wireOrder = append(wireOrder, request.Call().Method)
			if slices.Contains(wireOrder, "d.erase") {
				followUp <- struct{}{}
			}
			return 0, nil
		},
	}
	e := newEngine(func(context.Context) (sessionRPC, error) { return mock, nil }, Config{
		Intervals: PollIntervals{IdleActive: time.Hour, IdleFull: time.Hour, IdleGlobal: time.Hour, Swarm: time.Hour},
		OnUpdate: func(update Update) {
			if update.Global != nil {
				firstPoll <- struct{}{}
			}
		},
	})
	if _, err := e.QueueCommand(Command{UserID: "operator", Action: Remove, Hashes: []string{"A"}}); !errors.Is(err, ErrDisconnected) {
		t.Fatalf("disconnected command: %v", err)
	}
	done := make(chan error, 1)
	go func() { done <- e.Run(ctx) }()
	t.Cleanup(func() {
		cancel()
		if err := <-done; !errors.Is(err, context.Canceled) {
			t.Errorf("engine run: %v", err)
		}
		index := slices.Index(wireOrder, "d.erase")
		if index < 0 || index+1 >= len(wireOrder) || wireOrder[index+1] != "d.multicall2" {
			t.Errorf("command did not precede refreshed full poll: %v", wireOrder)
		}
	})
	select {
	case <-firstPoll:
	case <-time.After(time.Second):
		t.Fatal("initial poll never reached Global")
	}
	reply, err := e.QueueCommand(Command{UserID: "operator", Action: Remove, Hashes: []string{"A"}})
	if err != nil {
		t.Fatal(err)
	}
	select {
	case report := <-reply:
		if report.Results[0].Error != "" {
			t.Fatal(report.Results[0].Error)
		}
	case <-time.After(time.Second):
		t.Fatal("command did not wake idle poller")
	}
	// The command report is sent before its follow-up poll. Wait for it rather
	// than canceling between those steps.
	select {
	case <-followUp:
	case <-time.After(time.Second):
		t.Fatal("command did not refresh the torrent list")
	}
}
