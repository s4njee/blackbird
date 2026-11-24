package main

import (
	"context"
	"encoding/json"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"github.com/coder/websocket"
	"github.com/coder/websocket/wsjson"

	"rstorrent/web/protocol"
)

func TestLiveSnapshotAndUpdates(t *testing.T) {
	server := httptest.NewServer(newModel(4000, 2500, time.Now()).routes())
	defer server.Close()
	ctx, cancel := context.WithTimeout(t.Context(), 5*time.Second)
	defer cancel()
	conn, _, err := websocket.Dial(ctx, "ws"+strings.TrimPrefix(server.URL, "http")+"/api/live",
		&websocket.DialOptions{CompressionMode: websocket.CompressionNoContextTakeover})
	if err != nil {
		t.Fatal(err)
	}
	defer conn.CloseNow()
	conn.SetReadLimit(4 << 20)

	var hello protocol.Hello
	var snapshot protocol.Snapshot
	if err := wsjson.Read(ctx, conn, &hello); err != nil {
		t.Fatal(err)
	}
	if err := wsjson.Read(ctx, conn, &snapshot); err != nil {
		t.Fatal(err)
	}
	if hello.T != "hello" || hello.Epoch == "" || hello.Epoch != snapshot.Epoch || snapshot.T != "snapshot" ||
		len(snapshot.IDs) != 4000 || len(snapshot.Cols) != len(hello.Columns) {
		t.Fatal("invalid hello/snapshot")
	}
	for _, col := range snapshot.Cols {
		if len(col) != len(snapshot.IDs) {
			t.Fatal("column length differs from ids")
		}
	}

	if err := wsjson.Write(ctx, conn, protocol.Sub{T: "sub", Torrents: true, Global: true, History: true}); err != nil {
		t.Fatal(err)
	}
	focus := hash(7)
	if err := wsjson.Write(ctx, conn, protocol.Focus{T: "focus", Hash: &focus, Tab: "files"}); err != nil {
		t.Fatal(err)
	}
	want := map[string]bool{"history": true, "detail": true, "delta": true, "global": true}
	for len(want) != 0 {
		_, data, err := conn.Read(ctx)
		if err != nil {
			t.Fatalf("still waiting for %v: %v", want, err)
		}
		var tag struct{ T string }
		if err := json.Unmarshal(data, &tag); err != nil {
			t.Fatal(err)
		}
		if tag.T == "snapshot" {
			if err := json.Unmarshal(data, &snapshot); err != nil {
				t.Fatal(err)
			}
		}
		if tag.T == "delta" && want["delta"] {
			var delta protocol.Delta
			if err := json.Unmarshal(data, &delta); err != nil {
				t.Fatal(err)
			}
			if delta.Seq != snapshot.Seq+1 || len(delta.Changed) != 2500 {
				t.Fatalf("unexpected delta seq=%d from %d (%d changes)", delta.Seq, snapshot.Seq, len(delta.Changed))
			}
		}
		delete(want, tag.T)
	}
}

func TestCannedRESTResponses(t *testing.T) {
	model := newModel(200, 0, time.Now())
	handler := model.routes()
	for _, tc := range []struct {
		method, path, request, contains string
		status                          int
	}{
		{"GET", "session", "", `"csrfToken":"fakelive"`, 200},
		{"GET", "torrents/" + hash(0) + "/files", "", "debian", 200},
		{"GET", "torrents/" + hash(300) + "/files", "", "unknown torrent", 404},
		{"POST", "torrents/actions", `{"action":"start","selector":{"filter":{"status":"stopped"},"except":[]}}`, hash(76), 200},
		{"POST", "torrents/remove", `{"hashes":["` + hash(300) + `"],"withData":false}`, "unknown torrent", 200},
		{"POST", "torrents", `{"uris":["https://example.invalid/one.torrent"],"options":{}}`, "one.torrent", 200},
		{"GET", "fs/complete?path=/mnt/ar", "", `["/mnt/archive"]`, 200},
	} {
		request := httptest.NewRequest(tc.method, api+tc.path, strings.NewReader(tc.request))
		response := httptest.NewRecorder()
		handler.ServeHTTP(response, request)
		if response.Code != tc.status || !strings.Contains(response.Body.String(), tc.contains) {
			t.Errorf("%s %s: got %d %s", tc.method, tc.path, response.Code, response.Body.String())
		}
	}
}
