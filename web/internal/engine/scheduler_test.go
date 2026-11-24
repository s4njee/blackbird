package engine

import (
	"context"
	"errors"
	"fmt"
	"slices"
	"strings"
	"testing"
	"time"

	"rstorrent/web/internal/rpc"
	"rstorrent/web/internal/rpc/wire"
)

func TestSchedulerIntervalsAndBackoff(t *testing.T) {
	config := PollIntervals{}
	for _, test := range []struct {
		count             int
		idle              bool
		active, full, all time.Duration
	}{
		{1, false, 1, 5, 1},
		{5_000, false, 1, 10, 1},
		{10_000, false, 2, 10, 1},
		{25_000, false, 2, 25, 1},
		{10_000, true, 5, 30, 5},
	} {
		if a, f, g := config.active(test.count, test.idle), config.full(test.count, test.idle), config.global(test.idle); a != test.active*time.Second || f != test.full*time.Second || g != test.all*time.Second {
			t.Fatalf("count %d idle %t: %s %s %s", test.count, test.idle, a, f, g)
		}
	}
	now := time.Now()
	s := scheduler{windowStart: now, windowBusy: 2 * time.Second}
	if s.adapt(now.Add(loadWindow-time.Millisecond)) || s.backoff != 0 {
		t.Fatal("backed off before observing 10 seconds")
	}
	for i := 1; i <= maxBackoff; i++ {
		s.windowBusy = 2 * time.Second
		now = now.Add(loadWindow)
		if !s.adapt(now) || s.backoff != uint8(i) {
			t.Fatalf("backoff: %d", s.backoff)
		}
	}
	s.windowBusy = 2 * time.Second
	now = now.Add(loadWindow)
	if s.adapt(now) || s.backoff != maxBackoff {
		t.Fatal("backoff exceeded cap")
	}
	for i := maxBackoff - 1; i >= 0; i-- {
		now = now.Add(loadWindow)
		if !s.adapt(now) || s.backoff != uint8(i) {
			t.Fatalf("recovery level: %d", s.backoff)
		}
	}
}

func TestSchedulerInterestUnion(t *testing.T) {
	e := newEngine(nil, Config{})
	rows := make([]SlimRow, 250)
	for i := range rows {
		rows[i].Hash = fmt.Sprintf("H%d", i)
	}
	e.applySlim(rows, Full)
	visible := make([]ID, 140)
	for i := range visible {
		visible[i] = ID(i)
	}
	e.SetInterest("one", Interest{Visible: visible, Focus: Focus{"h0", General}})
	for i := range visible {
		visible[i] = ID(i + 100)
	}
	e.SetInterest("two", Interest{Visible: visible, Focus: Focus{"H0", General}})
	e.SetInterest("three", Interest{Focus: Focus{"H0", PeerDetails}})
	e.SetInterest("log", Interest{Focus: Focus{"H0", LogDetails}})
	e.SetInterest("removed", Interest{Visible: []ID{999}, Focus: Focus{"unknown", General}})
	hashes, focus := e.interests()
	if len(hashes) != 200 || hashes[0] != "H0" || hashes[199] != "H199" {
		t.Fatalf("union: %v", hashes)
	}
	if !slices.Equal(focus, []Focus{{"H0", General}, {"H0", PeerDetails}}) {
		t.Fatalf("focused pairs: %v", focus)
	}
	e.RemoveBrowser("one")
	e.RemoveBrowser("three")
	if hashes, focus := e.interests(); len(hashes) != 140 || hashes[0] != "H100" || !slices.Equal(focus, []Focus{{"H0", General}}) {
		t.Fatalf("updated interest: %v %v", hashes, focus)
	}
}

type pollStub struct {
	batch func([]rpc.Call, map[int]rpc.RowFunc) ([]rpc.Result, error)
	read  func(rpc.RowRequest, rpc.RowFunc) (int, error)
}

func (pollStub) Info() rpc.DaemonInfo { return rpc.DaemonInfo{Protocol: rpc.JSON} }

func (p pollStub) Batch(_ context.Context, calls []rpc.Call, sinks map[int]rpc.RowFunc) ([]rpc.Result, error) {
	return p.batch(calls, sinks)
}

func (p pollStub) SystemBatch(ctx context.Context, calls []rpc.Call) ([]rpc.Result, error) {
	return p.Batch(ctx, calls, nil)
}

func (p pollStub) ReadRows(_ context.Context, request rpc.RowRequest, sink rpc.RowFunc) (int, error) {
	return p.read(request, request.RowSink(sink))
}

func TestSchedulerDiscardsPartialPoll(t *testing.T) {
	e := newEngine(nil, Config{})
	e.applySlim([]SlimRow{{Hash: "A"}, {Hash: "B"}}, Full)
	s := scheduler{engine: e, client: pollStub{read: func(_ rpc.RowRequest, sink rpc.RowFunc) (int, error) {
		row := sampleSlimCells("A", 20)
		if err := sink(row); err != nil {
			return 0, err
		}
		return 1, &wire.DecodeError{Detail: "incomplete row"}
	}}}
	var decode *wire.DecodeError
	if err := s.pollFull(t.Context()); !errors.As(err, &decode) {
		t.Fatalf("error: %v", err)
	}
	rows := e.Snapshot().Rows
	if len(rows) != 2 || rows[0].DownRate != 0 || rows[1].Hash != "B" {
		t.Fatalf("partial poll changed data: %+v", rows)
	}
}

func TestSchedulerActiveBatch(t *testing.T) {
	e := newEngine(nil, Config{})
	e.applySlim([]SlimRow{{Hash: "A"}}, Full)
	s := scheduler{engine: e, client: pollStub{batch: func(calls []rpc.Call, sinks map[int]rpc.RowFunc) ([]rpc.Result, error) {
		if len(calls) != 2 || calls[0].Method != "view.filter_all" || calls[1].Method != "d.multicall2" ||
			calls[0].Params[1] != activeView || calls[1].Params[1] != activeView {
			t.Fatalf("active batch: %+v", calls)
		}
		if err := sinks[1](sampleSlimCells("A", 20)); err != nil {
			return nil, err
		}
		return make([]rpc.Result, 2), nil
	}}}
	if err := s.pollActive(t.Context()); err != nil {
		t.Fatal(err)
	}
	if row := e.Snapshot().Rows[0]; row.DownRate != 20 || !row.Flags.Has(Started|Open|Transferring) {
		t.Fatalf("active row: %+v", row)
	}
}

func TestSchedulerStaticFilterFallback(t *testing.T) {
	const hash = "403292F50B669410959AE0AF95E04CDA83684826"
	e := newEngine(nil, Config{})
	e.applySlim([]SlimRow{{Hash: hash}}, Full)
	var methods []string
	s := scheduler{engine: e, client: pollStub{read: func(request rpc.RowRequest, _ rpc.RowFunc) (int, error) {
		call := request.Call()
		methods = append(methods, call.Method)
		if call.Method == "d.multicall.filtered" {
			if call.Params[2] != "equal={d.hash=,cat="+hash+"}" {
				t.Fatalf("filter: %v", call.Params[2])
			}
			return 0, &rpc.Fault{Message: "method not found"}
		}
		return 0, nil
	}}}
	for range 2 {
		if err := s.pollStatic(t.Context(), false); err != nil {
			t.Fatal(err)
		}
	}
	if !slices.Equal(methods, []string{"d.multicall.filtered", "d.multicall2", "d.multicall2"}) {
		t.Fatalf("static fetch methods: %v", methods)
	}
	if filter := staticFilter(map[string]struct{}{strings.Repeat(",", 40): {}}); filter != "" {
		t.Fatalf("malformed hash was used in an expression: %q", filter)
	}
}

func sampleSlimCells(hash string, downRate int64) []rpc.Cell {
	return []rpc.Cell{wire.Text(hash), wire.Integer(1), wire.Integer(1), wire.Integer(1),
		wire.Integer(0), wire.Integer(0), wire.Integer(downRate), wire.Integer(0),
		wire.Integer(0), wire.Text(""), wire.Integer(0), wire.Integer(0), wire.Integer(0),
		wire.Text(""), wire.Text(""), wire.Text("")}
}
