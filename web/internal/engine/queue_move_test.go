package engine

import (
	"slices"
	"strings"
	"testing"

	"blackbird/web/internal/rpc"
)

func TestQueueReorder(t *testing.T) {
	order := strings.Split("ABCDEF", "")
	sel := map[string]bool{"B": true, "D": true, "E": true}
	for _, tc := range []struct {
		command Command
		want    string
	}{
		{Command{Move: "top"}, "BDEACF"},
		{Command{Move: "bottom"}, "ACFBDE"},
		{Command{Move: "up"}, "BADECF"},
		{Command{Move: "down"}, "ACBFDE"},
		{Command{Position: 1}, "BDEACF"},
		{Command{Position: 2}, "ABDECF"},
		{Command{Position: 99}, "ACFBDE"},
	} {
		if got := strings.Join(reorder(order, sel, tc.command), ""); got != tc.want {
			t.Errorf("%+v: got %s, want %s", tc.command, got, tc.want)
		}
	}
	// Moving the first item up, or the last down, changes nothing.
	if got := strings.Join(reorder(order, map[string]bool{"A": true}, Command{Move: "up"}), ""); got != "ABCDEF" {
		t.Errorf("first up: %s", got)
	}
	if got := strings.Join(reorder(order, map[string]bool{"F": true}, Command{Move: "down"}), ""); got != "ABCDEF" {
		t.Errorf("last down: %s", got)
	}
}

func TestQueueMoveCommand(t *testing.T) {
	e := newEngine(nil, Config{})
	e.connection.Phase = Connected
	e.applySlim([]SlimRow{{Hash: "A"}, {Hash: "B"}, {Hash: "C"}}, Full)
	e.store.ApplyStatic([]StaticRow{{Hash: "A", QueuePosition: queueAt(1)}, {Hash: "B", QueuePosition: queueAt(2)}, {Hash: "C", QueuePosition: queueAt(3)}})
	var calls []rpc.Call
	s := scheduler{engine: e, client: pollStub{batch: func(batch []rpc.Call, _ map[int]rpc.RowFunc) ([]rpc.Result, error) {
		calls = append(calls, batch...)
		return make([]rpc.Result, len(batch)), nil
	}}}
	if _, err := e.QueueCommand(Command{UserID: "u", Action: QueueMove, Hashes: []string{"C"}}); err == nil {
		t.Fatal("a move without a direction must be refused")
	}
	if _, err := e.QueueCommand(Command{UserID: "u", Action: QueueMove, Hashes: []string{"C"}, Move: "sideways"}); err == nil {
		t.Fatal("unknown direction must be refused")
	}
	reply, err := e.QueueCommand(Command{UserID: "u", Action: QueueMove, Hashes: []string{"C", "missing"}, Move: "top"})
	if err != nil {
		t.Fatal(err)
	}
	if err := s.drainCommands(t.Context()); err != nil {
		t.Fatal(err)
	}
	report := <-reply
	if report.Results[0].Error != "" || report.Results[1].Error == "" {
		t.Fatalf("results %+v", report.Results)
	}
	// No lease is needed, and only changed positions are written.
	want := [][]any{{"C", queuePositionKey, "1"}, {"A", queuePositionKey, "2"}, {"B", queuePositionKey, "3"}}
	if len(calls) != 3 {
		t.Fatalf("calls %+v", calls)
	}
	for i, call := range calls {
		if call.Method != "d.custom.set" || !slices.Equal(call.Params, want[i]) {
			t.Fatalf("call %d = %+v", i, call)
		}
	}
	positions := map[string]uint32{}
	for _, row := range e.Snapshot().Rows {
		positions[row.Hash] = row.QueuePosition.Value
	}
	if positions["C"] != 1 || positions["A"] != 2 || positions["B"] != 3 {
		t.Fatalf("positions %v", positions)
	}
}
