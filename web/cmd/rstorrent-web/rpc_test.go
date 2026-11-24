package main

import (
	"bytes"
	"encoding/json"
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"reflect"
	"strings"
	"testing"
)

func TestRPCDebugCommands(t *testing.T) {
	type request struct {
		ID     int64  `json:"id"`
		Method string `json:"method"`
		Params []any  `json:"params"`
	}
	reply := func(call request) any {
		switch call.Method {
		case "system.client_version", "system.library_version":
			return "0.15.7"
		case "network.listen.port":
			return 51413
		case "dht.statistics":
			return map[string]any{"nodes": 7}
		case "system.echo":
			return call.Params
		case "d.multicall2":
			row := func(hash, name string, size int, active, open, complete bool) []any {
				fields := map[string]any{
					"d.hash=": hash, "d.name=": name, "d.size_bytes=": size, "d.completed_bytes=": 4,
					"d.state=": 1, "d.is_open=": open, "d.is_active=": active, "d.complete=": complete,
					"d.hashing=": 0, "d.message=": "", "d.down.rate=": 0, "d.up.rate=": 0,
					"d.ratio=": 1250, "d.custom1=": "iso", "d.load_date=": 1795500000,
					"d.timestamp.finished=": 0, "d.custom=rstorrent.queued": "",
				}
				values := make([]any, 0, len(call.Params)-2)
				for _, method := range call.Params[2:] {
					value, ok := fields[method.(string)]
					if !ok {
						t.Errorf("unexpected download field %v", method)
					}
					values = append(values, value)
				}
				return values
			}
			return [][]any{row(strings.Repeat("A", 40), "Large", 8, true, true, false),
				row(strings.Repeat("B", 40), "Small", 4, true, true, true)}
		default:
			return 0
		}
	}
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		body, err := io.ReadAll(r.Body)
		if err != nil || len(body) == 0 {
			t.Error("empty RPC request")
			w.WriteHeader(http.StatusBadRequest)
			return
		}
		if body[0] == '[' {
			var calls []request
			if err := json.Unmarshal(body, &calls); err != nil {
				t.Error(err)
				w.WriteHeader(http.StatusBadRequest)
				return
			}
			results := make([]map[string]any, len(calls))
			for i, call := range calls {
				results[i] = map[string]any{"id": call.ID, "result": reply(call)}
			}
			json.NewEncoder(w).Encode(results)
			return
		}
		var call request
		if err := json.Unmarshal(body, &call); err != nil {
			t.Error(err)
			w.WriteHeader(http.StatusBadRequest)
			return
		}
		json.NewEncoder(w).Encode(map[string]any{"id": call.ID, "result": reply(call)})
	}))
	t.Cleanup(server.Close)
	t.Setenv("RSTORRENT_WEB_LISTEN", "127.0.0.1:8080")
	t.Setenv("RSTORRENT_WEB_DAEMON_URL", "")
	config := filepath.Join(t.TempDir(), "config.toml")
	if err := os.WriteFile(config, nil, 0o600); err != nil {
		t.Fatal(err)
	}
	invoke := func(args []string) []byte {
		t.Helper()
		var out, log bytes.Buffer
		base := []string{"rpc", "--config", config}
		if err := run(t.Context(), append(base, args...), &out, &log); err != nil {
			t.Fatalf("rpc %s: %v", args[0], err)
		}
		if !strings.Contains(log.String(), `"rpc":"json"`) {
			t.Fatal("expected connection metadata on stderr")
		}
		return out.Bytes()
	}
	var echo []any
	if err := json.Unmarshal(invoke([]string{"--url", server.URL, "call", "system.echo", "-1", `["x",2]`, "plain"}), &echo); err != nil ||
		!reflect.DeepEqual(echo, []any{float64(-1), []any{"x", float64(2)}, "plain"}) {
		t.Fatalf("unexpected call output %+v: %v", echo, err)
	}
	var torrent rpcTorrent
	if err := json.Unmarshal(invoke([]string{"list", "--url", server.URL, "--json", "--sort", "size", "--reverse", "--limit", "1"}), &torrent); err != nil ||
		torrent.Name != "Large" || torrent.Status != "Downloading" || torrent.Progress != 0.5 || torrent.Ratio != 1.25 {
		t.Fatalf("unexpected list output %+v: %v", torrent, err)
	}
	var stats transferStats
	if err := json.Unmarshal(invoke([]string{"stats", "--url", server.URL, "--json"}), &stats); err != nil ||
		stats.Torrents != 2 || stats.Port != 51413 || stats.DHTNodes == nil || *stats.DHTNodes != 7 || stats.ByStatus["Seeding"] != 1 {
		t.Fatalf("unexpected stats output %+v: %v", stats, err)
	}
	bench := invoke([]string{"bench", "--url", server.URL, "--fields", "3", "--repeat", "2"})
	if !bytes.Contains(bench, []byte("3 fields over json: 2 rows")) {
		t.Fatalf("unexpected bench output %q", bench)
	}
}
