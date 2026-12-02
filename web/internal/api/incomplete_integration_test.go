//go:build integration

package api

import (
	"context"
	"crypto/rand"
	"crypto/sha1"
	"encoding/hex"
	"fmt"
	"log/slog"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"rstorrent/web/internal/config"
	"rstorrent/web/internal/engine"
)

// TestIncompleteFolderDocker runs E31.3 end to end on rtorrent 0.15.7 from
// docker/rtorrent-0.15: the server loads a new torrent into the incomplete
// folder, its data completes there, rtorrent's move rule (E26.1) moves it
// to the label's folder, and the server logs the move. The harness has no
// peers, so the test writes the data into the incomplete folder itself, as
// a download would; the hash check that completes it fires the rule.
//
//	go test ./internal/api -tags integration -run IncompleteFolderDocker -v
//
// RSTORRENT_SCGI_URL selects the daemon (default scgi://127.0.0.1:15000);
// RSTORRENT_DOWNLOADS is its /downloads folder here (default the harness's).
func TestIncompleteFolderDocker(t *testing.T) {
	address := os.Getenv("RSTORRENT_SCGI_URL")
	if address == "" {
		address = "scgi://127.0.0.1:15000"
	}
	host := os.Getenv("RSTORRENT_DOWNLOADS")
	if host == "" {
		host = "../../../docker/rtorrent-0.15/run/downloads"
	}
	id := make([]byte, 4)
	rand.Read(id)
	dir := "incomplete-" + hex.EncodeToString(id)
	local := filepath.Join(host, dir)
	if err := os.MkdirAll(filepath.Join(local, "incomplete"), 0o755); err != nil {
		t.Skipf("can't write the daemon's downloads folder %s: %v", host, err)
	}
	t.Cleanup(func() { os.RemoveAll(local) })
	daemon := "/downloads/" + dir

	cfg := testConfig(t)
	cfg.Daemon.URL = address
	cfg.Polling.Full = config.Duration(time.Second)
	// The daemon's paths; the server only checks that folders lie inside.
	cfg.DownloadRoots = []string{"/downloads"}
	logs := &logBuffer{}
	server, err := New(cfg, slog.New(slog.NewTextHandler(logs, nil)), Options{})
	if err != nil {
		t.Fatal(err)
	}
	ctx, cancel := context.WithCancel(context.Background())
	t.Cleanup(cancel)
	go server.daemon.engine.Run(ctx)
	go server.hub.Run(ctx)
	ts, cookie, csrf := signedIn(t, server)
	h := &harness{t: t, server: server, http: ts, cookie: cookie, csrf: csrf, logs: logs}
	h.waitFor(func(s engine.Snapshot) bool { return s.Connection.Phase == engine.Connected })

	h.patch("/api/v1/settings", fmt.Sprintf(`{"values":{"rstorrent.incomplete_dir":%q}}`, daemon+"/incomplete"))
	if r := h.patch("/api/v1/prefs", fmt.Sprintf(`{"labelPaths":{"tv":%q}}`, daemon+"/tv")); r.status != 200 {
		t.Fatalf("prefs = %d %s", r.status, r.body)
	}

	// A torrent whose data has "downloaded" into the incomplete folder.
	name := "episode-" + hex.EncodeToString(id)
	data := make([]byte, 50_000)
	rand.Read(data)
	if err := os.WriteFile(filepath.Join(local, "incomplete", name), data, 0o644); err != nil {
		t.Fatal(err)
	}
	torrent, hash := realTorrent(name, data)
	if got := addResult(t, h.upload(`{"label":"tv"}`, map[string][]byte{name + ".torrent": torrent})); len(got.Accepted) != 1 {
		t.Fatalf("add: %+v", got)
	}
	t.Cleanup(func() {
		if client, err := server.daemon.Client(context.Background()); err == nil {
			client.Call(context.Background(), "d.erase", hash)
		}
	})

	began := time.Now()
	// rtorrent checks it, finds it complete in the incomplete folder, and moves it.
	client, err := server.daemon.Client(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	for {
		directory, _ := client.Call(context.Background(), "d.directory", hash)
		complete, _ := client.Call(context.Background(), "d.complete", hash)
		if directory == daemon+"/tv" && complete == int64(1) {
			break
		}
		if time.Since(began) > 30*time.Second {
			t.Fatalf("not moved: directory %v, complete %v", directory, complete)
		}
		time.Sleep(200 * time.Millisecond)
	}
	if _, err := os.Stat(filepath.Join(local, "tv", name)); err != nil {
		t.Fatalf("data not in the final folder: %v", err)
	}
	if _, err := os.Stat(filepath.Join(local, "incomplete", name)); err == nil {
		t.Fatal("data still in the incomplete folder")
	}
	t.Logf("moved after %v", time.Since(began).Round(time.Millisecond))
	// The server logs it in the torrent's log.
	// The engine sees the new folder on its next static refresh; ask for one.
	deadline := time.Now().Add(60 * time.Second)
	for {
		server.daemon.engine.Refresh()
		waitRow(t, h, hash, func(engine.Torrent) bool { return true })
		server.automation.Tick(context.Background())
		logged := false
		for _, e := range server.daemon.engine.Events(hash) {
			logged = logged || strings.Contains(e.Message, "rtorrent moved it to "+daemon+"/tv")
		}
		if logged {
			t.Logf("logged after %v", time.Since(began).Round(time.Millisecond))
			break
		}
		if time.Now().After(deadline) {
			t.Fatalf("no move in the log: %+v", server.daemon.engine.Events(hash))
		}
		time.Sleep(500 * time.Millisecond)
	}
}

func waitRow(t *testing.T, h *harness, hash string, ok func(engine.Torrent) bool) engine.Torrent {
	t.Helper()
	deadline := time.Now().Add(30 * time.Second)
	for {
		if row, found := h.server.source.Torrent(hash); found && ok(row) {
			return row
		}
		if time.Now().After(deadline) {
			row, _ := h.server.source.Torrent(hash)
			t.Fatalf("timed out; row %+v", row)
		}
		time.Sleep(200 * time.Millisecond)
	}
}

// realTorrent builds a single-file .torrent for data, with correct piece hashes.
func realTorrent(name string, data []byte) ([]byte, string) {
	const pieceLength = 16384
	var pieces []byte
	for start := 0; start < len(data); start += pieceLength {
		sum := sha1.Sum(data[start:min(start+pieceLength, len(data))])
		pieces = append(pieces, sum[:]...)
	}
	info := fmt.Sprintf("d6:lengthi%de4:name%d:%s12:piece lengthi%de6:pieces%d:%se", len(data), len(name), name, pieceLength, len(pieces), pieces)
	sum := sha1.Sum([]byte(info))
	return []byte("d8:announce17:http://t.invalid/4:info" + info + "e"), strings.ToUpper(hex.EncodeToString(sum[:]))
}
