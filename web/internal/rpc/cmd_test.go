package rpc

import (
	"encoding/json"
	"io"
	"net/http"
	"net/http/httptest"
	"reflect"
	"slices"
	"sync"
	"testing"
)

func TestMulticallBuildersUseTargetsAndColumnOrder(t *testing.T) {
	d, err := DownloadMulticall("main", DownloadHash, DownloadQueuePosition, DownloadTrackerScrape)
	if err != nil {
		t.Fatal(err)
	}
	want := Call{Method: "d.multicall2", Params: []any{
		"", "main", "d.hash=", "d.custom=rstorrent.qpos", DownloadTrackerScrape.Field().Method,
	}}
	if got := d.Call(); !reflect.DeepEqual(got, want) {
		t.Fatalf("command = %+v; want %+v", got, want)
	}
	if _, err := DownloadMulticall("main", DownloadField(255)); err == nil {
		t.Fatal("invalid field produced a call")
	}
	custom, err := DownloadGet("hash", DownloadAddTime)
	if err != nil || !reflect.DeepEqual(custom, Call{Method: "d.custom", Params: []any{"hash", "addtime"}}) {
		t.Fatalf("unexpected custom getter %+v (%v)", custom, err)
	}
	raw := LoadRaw([]byte{0, 255}, true, LoadDirectory(`/mount/file "one"`), LoadLabel(`a\b`), LoadPriority(2))
	want = Call{Method: "load.raw_start", Params: []any{
		"", []byte{0, 255}, `d.directory.set="/mount/file \"one\""`, `d.custom1.set="a\\b"`, "d.priority.set=2",
	}}
	if !reflect.DeepEqual(raw, want) {
		t.Fatalf("unexpected raw load command: %+v", raw)
	}
	for _, tc := range []struct {
		got  Call
		want Call
	}{
		{DownloadDirectoryBaseSet("HASH", "/data"), Call{Method: "d.directory_base.set", Params: []any{"HASH", "/data"}}},
		{ThrottleUpGroup("seed", 1000), Call{Method: "throttle.up", Params: []any{"", "seed", "1000"}}},
		{ThrottleDownLimitSet(42), Call{Method: "throttle.global_down.max_rate.set", Params: []any{"", int64(42)}}},
		{ViewFilterAll("active"), Call{Method: "view.filter_all", Params: []any{"", "active"}}},
	} {
		if !reflect.DeepEqual(tc.got, tc.want) {
			t.Fatalf("got %+v; want %+v", tc.got, tc.want)
		}
	}
}

func TestBulkChunksAt500AndPreservesOrder(t *testing.T) {
	var mu sync.Mutex
	var counts []int
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		raw, err := io.ReadAll(r.Body)
		if err != nil {
			t.Error(err)
			return
		}
		if len(raw) != 0 && raw[0] == '{' {
			io.WriteString(w, `{"id":0,"jsonrpc":"2.0","result":"0.15.7"}`)
			return
		}
		var calls []struct {
			ID     int   `json:"id"`
			Params []int `json:"params"`
		}
		if err := json.Unmarshal(raw, &calls); err != nil {
			t.Error(err)
			return
		}
		mu.Lock()
		counts = append(counts, len(calls))
		mu.Unlock()
		results := make([]map[string]any, len(calls))
		for i, call := range calls {
			results[i] = map[string]any{"id": call.ID, "result": call.Params[0]}
		}
		json.NewEncoder(w).Encode(results)
	}))
	t.Cleanup(server.Close)
	client, err := Connect(t.Context(), testTransport(t, server.URL, TransportOptions{}), Auto, nil)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(client.CloseIdleConnections)
	calls := make([]Call, 1001)
	for i := range calls {
		calls[i] = Call{Method: "demo", Params: []any{i}}
	}
	results, err := client.Bulk(t.Context(), calls)
	if err != nil || len(results) != len(calls) {
		t.Fatalf("bulk returned %d results, %v", len(results), err)
	}
	for i, result := range results {
		if result.Fault != nil || result.Value != int64(i) {
			t.Fatalf("unexpected result %d: %+v", i, result)
		}
	}
	mu.Lock()
	defer mu.Unlock()
	if !slices.Equal(counts, []int{500, 500, 1}) {
		t.Fatalf("unexpected batch sizes: %v", counts)
	}
}
