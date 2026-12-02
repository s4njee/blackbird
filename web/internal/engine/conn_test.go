package engine

import (
	"context"
	"encoding/json"
	"errors"
	"io"
	"net"
	"net/http"
	"strings"
	"sync/atomic"
	"testing"
	"time"

	"blackbird/web/internal/rpc"
)

func TestReconnectBackoff(t *testing.T) {
	for i, seconds := range []int{1, 2, 4, 8, 16, 30, 30, 30} {
		if got, want := reconnectDelay(uint32(i+1)), time.Duration(seconds)*time.Second; got != want {
			t.Fatalf("attempt %d: %s, want %s", i+1, got, want)
		}
	}
}

func TestReconnectRestartsMockMidPoll(t *testing.T) {
	first := &reconnectDaemon{hashes: []string{"A", "B"}, version: "old", dropped: make(chan struct{})}
	address, stopFirst := serveReconnectDaemon(t, "127.0.0.1:0", first)
	endpoint, err := rpc.ParseEndpoint("http://" + address + "/RPC2")
	if err != nil {
		t.Fatal(err)
	}
	transport, err := rpc.NewTransport(endpoint, rpc.TransportOptions{RequestTimeout: time.Second})
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(transport.CloseIdleConnections)
	updates := make(chan Update, 10)
	e := New(transport, rpc.Auto, Config{
		Intervals: PollIntervals{IdleFull: 30 * time.Millisecond},
		OnUpdate: func(update Update) {
			if update.Connection != nil {
				updates <- update
			}
		},
	})
	ctx, cancel := context.WithCancel(t.Context())
	done := make(chan error, 1)
	go func() { done <- e.Run(ctx) }()
	t.Cleanup(func() {
		cancel()
		if err := <-done; !errors.Is(err, context.Canceled) {
			t.Errorf("engine run: %v", err)
		}
	})
	next := func(phase ConnectionPhase) Update {
		t.Helper()
		select {
		case update := <-updates:
			if update.Connection.Phase != phase {
				t.Fatalf("expected %s, got %+v", phase, update.Connection)
			}
			return update
		case <-time.After(5 * time.Second):
			t.Fatalf("no %s update", phase)
			return Update{}
		}
	}
	next(Connecting)
	if update := next(Connected); len(update.Delta.Added) != 2 || len(update.Delta.Changed) != 0 {
		t.Fatalf("initial resync delta: %+v", update.Delta)
	}
	before := e.Snapshot()
	if len(before.Rows) != 2 || before.Rows[0].Name != "A old" || before.Rows[1].Name != "B old" || before.Connection.Stale {
		t.Fatalf("initial snapshot: %+v", before)
	}

	first.cut.Store(true)
	select {
	case <-first.dropped:
	case <-time.After(time.Second):
		t.Fatal("mock was never polled")
	}
	stopFirst()
	if state := next(Reconnecting).Connection; state.Attempt != 1 || state.RetryIn != time.Second ||
		!state.Stale || !strings.Contains(state.Error, "closed inside its HTTP body") {
		t.Fatalf("connection after interrupted poll: %+v", state)
	}
	during := e.Snapshot()
	if during.Epoch != before.Epoch || len(during.Rows) != 2 || during.Rows[0].Name != "A old" ||
		during.Rows[1].Name != "B old" || !during.Connection.Stale {
		t.Fatalf("the stale snapshot changed: %+v", during)
	}
	if _, err := e.QueueCommand(Command{UserID: "operator", Action: Pause, Hashes: []string{"A"}}); !errors.Is(err, ErrDisconnected) {
		t.Fatalf("mutation during outage: %v", err)
	}
	if state := next(Reconnecting).Connection; state.Attempt != 2 || state.RetryIn != 2*time.Second || !state.Stale {
		t.Fatalf("after retry against stopped daemon: %+v", state)
	}
	second := &reconnectDaemon{hashes: []string{"B", "C"}, version: "new"}
	serveReconnectDaemon(t, address, second)
	afterUpdate := next(Connected)
	after := e.Snapshot()
	if after.Connection.Stale || after.Connection.Daemon.Version != "new" || after.Epoch != before.Epoch ||
		len(after.Rows) != 2 || after.Rows[0].ID != before.Rows[1].ID || after.Rows[0].Name != "B new" ||
		after.Rows[1].Name != "C new" || !after.Rows[1].Flags.Has(HasStatic) {
		t.Fatalf("resynced snapshot: %+v", after)
	}
	delta := afterUpdate.Delta
	if len(delta.Removed) != 1 || delta.Removed[0].Hash != "A" ||
		len(delta.Added) != 1 || delta.Added[0].Hash != "C" ||
		len(delta.Changed) != 1 || delta.Changed[0].Hash != "B" || delta.Changed[0].Mask&Name == 0 {
		t.Fatalf("resync delta: %+v", delta)
	}
	if first.viewAdded.Load() != 1 || second.viewAdded.Load() != 1 ||
		first.viewFiltered.Load() != 1 || second.viewFiltered.Load() != 1 {
		t.Fatal("custom active view was not installed for both sessions")
	}
}

type reconnectCall struct {
	Method string
	ID     json.RawMessage
	Params []json.RawMessage
}

type reconnectDaemon struct {
	hashes       []string
	version      string
	cut          atomic.Bool
	dropped      chan struct{}
	viewAdded    atomic.Int64
	viewFiltered atomic.Int64
}

func serveReconnectDaemon(t *testing.T, address string, daemon *reconnectDaemon) (string, func()) {
	t.Helper()
	listener, err := net.Listen("tcp", address)
	if err != nil {
		t.Fatal(err)
	}
	server := &http.Server{Handler: http.HandlerFunc(daemon.serve)}
	done := make(chan struct{})
	go func() {
		defer close(done)
		if err := server.Serve(listener); !errors.Is(err, http.ErrServerClosed) {
			t.Errorf("mock HTTP server: %v", err)
		}
	}()
	stop := func() {
		server.Close()
		<-done
	}
	t.Cleanup(stop)
	return listener.Addr().String(), stop
}

func (d *reconnectDaemon) serve(w http.ResponseWriter, r *http.Request) {
	body, err := io.ReadAll(r.Body)
	if err != nil || len(body) == 0 {
		w.WriteHeader(http.StatusBadRequest)
		return
	}
	w.Header().Set("Content-Type", "application/json")
	if body[0] == '[' {
		var calls []reconnectCall
		if json.Unmarshal(body, &calls) != nil {
			w.WriteHeader(http.StatusBadRequest)
			return
		}
		results := make([]any, 0, len(calls))
		for _, call := range calls {
			results = append(results, d.result(call))
		}
		json.NewEncoder(w).Encode(results)
		return
	}
	var call reconnectCall
	if json.Unmarshal(body, &call) != nil {
		w.WriteHeader(http.StatusBadRequest)
		return
	}
	if call.Method == "d.multicall2" && len(call.Params) == len(slimFields)+2 && d.cut.CompareAndSwap(true, false) {
		w.Header().Set("Content-Length", "1024")
		io.WriteString(w, "{\"jsonrpc\":\"2.0\",\"id\":0,\"result\":[")
		http.NewResponseController(w).Flush()
		close(d.dropped)
		return
	}
	json.NewEncoder(w).Encode(d.result(call))
}

func (d *reconnectDaemon) result(call reconnectCall) map[string]any {
	var value any = 0
	switch call.Method {
	case "system.client_version", "system.library_version":
		value = d.version
	case "view.add":
		d.viewAdded.Add(1)
	case "view.filter":
		d.viewFiltered.Add(1)
	case "d.multicall2":
		rows := make([][]any, 0, len(d.hashes))
		if string(call.Params[1]) == "\"main\"" {
			for _, hash := range d.hashes {
				switch len(call.Params) {
				case len(slimFields) + 2:
					rows = append(rows, []any{hash, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, 0, "", "", ""})
				case len(staticFields) + 2:
					rows = append(rows, []any{hash, hash + " " + d.version, 100, 20, 5, "", "/tmp", 1, 1, "", 0, 1, 0, 0, 0, 2, "", "", "", "", ""})
				default:
					rows = append(rows, []any{hash, ""})
				}
			}
		}
		value = rows
	}
	return map[string]any{"jsonrpc": "2.0", "id": call.ID, "result": value}
}
