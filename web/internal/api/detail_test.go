package api

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"net/http"
	"os"
	"path/filepath"
	"rstorrent/web/internal/config"
	"strings"
	"testing"
	"time"

	"github.com/coder/websocket"
	"github.com/santhosh-tekuri/jsonschema/v6"

	"rstorrent/web/internal/engine"
	"rstorrent/web/protocol"
)

var schemaCompiler = func() *jsonschema.Compiler {
	file, err := os.Open("../../protocol/schema.json")
	if err != nil {
		panic(err)
	}
	defer file.Close()
	root, err := jsonschema.UnmarshalJSON(file)
	if err != nil {
		panic(err)
	}
	compiler := jsonschema.NewCompiler()
	if err := compiler.AddResource("https://rstorrent.invalid/protocol/v0/schema.json", root); err != nil {
		panic(err)
	}
	return compiler
}()

// conforms checks a response body against a schema definition.
func conforms(t *testing.T, name string, body []byte) {
	t.Helper()
	definition, err := schemaCompiler.Compile("https://rstorrent.invalid/protocol/v0/schema.json#/definitions/" + name)
	if err != nil {
		t.Fatal(err)
	}
	value, err := jsonschema.UnmarshalJSON(bytes.NewReader(body))
	if err != nil {
		t.Fatal(err)
	}
	if err := definition.Validate(value); err != nil {
		t.Fatalf("%s: %v\n%.300s", name, err, body)
	}
}

func TestDetailEndpoints(t *testing.T) {
	h := newHarness(t, 4, nil)
	row := h.waitFor(func(s engine.Snapshot) bool {
		for _, r := range s.Rows {
			if r.Flags.Has(engine.HasStatic) && r.Files > 1 {
				return true
			}
		}
		return false
	}).Rows[0]
	for _, r := range h.rows() {
		if r.Files > 1 {
			row = r
			break
		}
	}
	base := "/api/v1/torrents/" + strings.ToLower(row.Hash)
	for path, schema := range map[string]string{
		"/files": "Files", "/peers": "Peers", "/trackers": "Trackers",
		"/transfer": "Transfer", "/pieces": "Pieces", "/magnet": "Magnet", "/general": "General",
	} {
		reply := h.get(base + path)
		if reply.status != 200 {
			t.Fatalf("%s = %d %s", path, reply.status, reply.body)
		}
		conforms(t, schema, reply.body)
	}
	var files []protocol.File
	h.get(base+"/files").decode(t, &files)
	if len(files) != int(row.Files) {
		t.Fatalf("%d files, the torrent has %d", len(files), row.Files)
	}
	var magnet protocol.Magnet
	h.get(base+"/magnet").decode(t, &magnet)
	if !strings.HasPrefix(magnet.URI, "magnet:?xt=urn:btih:"+strings.ToLower(row.Hash)) {
		t.Fatalf("magnet %s", magnet.URI)
	}

	// File priorities.
	if r := h.post(base+"/files/priority", `{"indexes":[0,1],"priority":"high"}`); r.status != 200 {
		t.Fatalf("priority = %d %s", r.status, r.body)
	}
	h.get(base+"/files").decode(t, &files)
	if files[0].Priority != "high" || files[1].Priority != "high" {
		t.Fatalf("priorities %+v", files[:2])
	}
	for body, want := range map[string]string{
		`{"indexes":[0],"priority":"urgent"}`: "skip, normal or high",
		`{"indexes":[999],"priority":"skip"}`: "doesn't exist",
		`{"indexes":[0,0],"priority":"skip"}`: "twice",
		`{"indexes":[],"priority":"skip"}`:    "empty",
	} {
		if r := h.post(base+"/files/priority", body); r.status != 400 || !strings.Contains(string(r.body), want) {
			t.Errorf("%s: %d %s", body, r.status, r.body)
		}
	}

	// Trackers: add one, then disable it.
	var trackers []protocol.Tracker
	h.get(base+"/trackers").decode(t, &trackers)
	before := 0
	for _, tracker := range trackers {
		if !strings.HasPrefix(tracker.URL, "[") {
			before++
		}
	}
	if r := h.post(base+"/trackers", `{"action":"add","url":"udp://added.example:1337/announce","group":0}`); r.status != 200 {
		t.Fatalf("add tracker = %d %s", r.status, r.body)
	}
	h.waitFor(func(engine.Snapshot) bool {
		got, _ := h.torrent(row.Hash)
		return strings.Contains(got.TrackerURLs, "added.example")
	})
	h.get(base+"/trackers").decode(t, &trackers)
	added := -1
	for i, tracker := range trackers {
		if tracker.URL == "udp://added.example:1337/announce" {
			added = i
		}
	}
	if added < 0 {
		t.Fatalf("added tracker missing: %+v", trackers)
	}
	if r := h.post(base+"/trackers", fmt.Sprintf(`{"action":"disable","index":%d}`, added)); r.status != 200 {
		t.Fatalf("disable = %d %s", r.status, r.body)
	}
	h.get(base+"/trackers").decode(t, &trackers)
	if trackers[added].Enabled {
		t.Fatal("the tracker is still enabled")
	}
	for body, want := range map[string]string{
		`{"action":"add","url":"ftp://x/announce","group":0}`:   "http, https or udp",
		fmt.Sprintf(`{"action":"enable","index":%d}`, before+5): "global settings",
		`{"action":"remove","index":0}`:                         "add, enable or disable",
	} {
		if r := h.post(base+"/trackers", body); r.status != 400 || !strings.Contains(string(r.body), want) {
			t.Errorf("%s: %d %s", body, r.status, r.body)
		}
	}

	// Transfer carries the piece size and the General poll's fields.
	var transfer protocol.Transfer
	h.get(base+"/transfer").decode(t, &transfer)
	if transfer.PieceSize == 0 || transfer.Pieces == 0 || transfer.History == nil {
		t.Fatalf("transfer %+v", transfer)
	}

	// Peers: disconnect and ban by id.
	var peers []protocol.Peer
	h.get(base+"/peers").decode(t, &peers)
	if len(peers) > 0 {
		if peers[0].ID == "" {
			t.Fatalf("peer without an id: %+v", peers[0])
		}
		body := fmt.Sprintf(`{"action":"ban","ids":[%q]}`, peers[0].ID)
		if r := h.post(base+"/peers", body); r.status != 200 {
			t.Fatalf("ban = %d %s", r.status, r.body)
		}
	}
	for body, want := range map[string]string{
		`{"action":"kick","ids":["x"]}`:      "disconnect or ban",
		`{"action":"disconnect","ids":[]}`:   "1 to 1000",
		`{"action":"disconnect","ids":[""]}`: "not valid",
	} {
		if r := h.post(base+"/peers", body); r.status != 400 || !strings.Contains(string(r.body), want) {
			t.Errorf("%s: %d %s", body, r.status, r.body)
		}
	}

	if r := h.get("/api/v1/torrents/" + strings.Repeat("0", 40) + "/files"); r.status != 404 {
		t.Fatalf("unknown torrent = %d", r.status)
	}
	if r := h.get("/api/v1/torrents/nope/files"); r.status != 400 {
		t.Fatalf("bad hash = %d", r.status)
	}
	if r := h.do(http.MethodGet, base+"/files", nil, func(r *http.Request) { r.Header.Del("Cookie") }); r.status != 401 {
		t.Fatalf("signed out = %d", r.status)
	}
}

func TestDetailFramesForFocusedTorrent(t *testing.T) {
	h := newHarness(t, 3, nil)
	hash := h.rows()[0].Hash
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	conn, _, err := websocket.Dial(ctx, "ws"+strings.TrimPrefix(h.http.URL, "http")+"/api/live", &websocket.DialOptions{
		HTTPHeader: http.Header{"Cookie": {h.cookie.String()}, "Origin": {h.http.URL}},
	})
	if err != nil {
		t.Fatal(err)
	}
	defer conn.CloseNow()
	conn.SetReadLimit(64 << 20)
	focus := fmt.Sprintf(`{"t":"focus","hash":%q,"tab":"files"}`, hash)
	if err := conn.Write(ctx, websocket.MessageText, []byte(focus)); err != nil {
		t.Fatal(err)
	}
	for {
		_, data, err := conn.Read(ctx)
		if err != nil {
			t.Fatalf("no detail frame: %v", err)
		}
		var head struct{ T, Hash, Tab string }
		json.Unmarshal(data, &head)
		if head.T == "detail" {
			conforms(t, "Detail", data)
			if head.Hash != hash || head.Tab != "files" {
				t.Fatalf("detail for %s/%s", head.Hash, head.Tab)
			}
			return
		}
	}
}

func TestGeneralReadsTheSessionCopy(t *testing.T) {
	sessions := t.TempDir()
	h := newHarness(t, 2, func(c *config.Config) { c.SessionDir = sessions })
	row := h.rows()[0]
	info := "d6:lengthi30e4:name9:probe.bin12:piece lengthi16384e6:pieces20:" + strings.Repeat("\x00", 20) + "e"
	file := "d8:announce17:http://t.invalid/7:comment14:Official image10:created by9:mktorrent13:creation datei1700000000e4:info" + info + "e"
	if err := os.WriteFile(filepath.Join(sessions, row.Hash+".torrent"), []byte(file), 0o600); err != nil {
		t.Fatal(err)
	}
	reply := h.get("/api/v1/torrents/" + row.Hash + "/general")
	if reply.status != 200 {
		t.Fatalf("general = %d %s", reply.status, reply.body)
	}
	conforms(t, "General", reply.body)
	var general protocol.General
	reply.decode(t, &general)
	if !general.Metadata || general.Comment != "Official image" || general.CreatedBy != "mktorrent" || general.Hash != row.Hash ||
		general.PieceSize == 0 || general.Size != row.Size || general.Directory != row.Directory {
		t.Fatalf("general %+v", general)
	}
	// Without a session copy, the details are unknown, not an error.
	other := h.rows()[1]
	h.get("/api/v1/torrents/"+other.Hash+"/general").decode(t, &general)
	if general.Metadata || general.Comment != "" {
		t.Fatalf("missing file %+v", general)
	}
}
