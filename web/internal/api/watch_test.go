package api

import (
	"context"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"blackbird/web/internal/config"
	"blackbird/web/internal/torrentfile"
	"blackbird/web/protocol"
)

func TestWatchedFolderAddsDroppedTorrents(t *testing.T) {
	root := t.TempDir()
	h := newHarness(t, 1, func(c *config.Config) { c.DownloadRoots = []string{root} })
	for body, want := range map[string]string{
		`{"folders":[{"path":"/elsewhere/watch","start":true}]}`:                                                                            "inside a download root",
		fmt.Sprintf(`{"folders":[{"path":%q,"start":true}]}`, filepath.Join(root, "w", ".added")):                                           "where added files go",
		fmt.Sprintf(`{"folders":[{"path":%q,"start":true},{"path":%q,"start":false}]}`, filepath.Join(root, "w"), filepath.Join(root, "w")): "listed twice",
		fmt.Sprintf(`{"folders":[{"path":%q,"destination":"relative","start":true}]}`, filepath.Join(root, "w")):                            "absolute",
	} {
		if r := h.put("/api/v1/watch-folders", body); r.status != 400 || !strings.Contains(string(r.body), want) {
			t.Errorf("%s: %d %s", body, r.status, r.body)
		}
	}
	watch := filepath.Join(root, "watch")
	reply := h.put("/api/v1/watch-folders", fmt.Sprintf(`{"folders":[{"path":%q,"label":"tv","tags":["auto"],"start":false}]}`, watch))
	if reply.status != 200 {
		t.Fatalf("put = %d %s", reply.status, reply.body)
	}
	conforms(t, "WatchFolders", reply.body)
	var saved protocol.WatchFolders
	h.get("/api/v1/watch-folders").decode(t, &saved)
	if len(saved.Folders) != 1 || saved.Folders[0].Path != watch || saved.Folders[0].Tags[0] != "auto" {
		t.Fatalf("saved %+v", saved)
	}
	if info, err := os.Stat(watch); err != nil || !info.IsDir() {
		t.Fatal("the folder should be created")
	}

	// Drop a .torrent; the next evaluation adds it with the folder's options.
	data := torrentBytes(t, "dropped", 2000)
	info, _ := torrentfile.Parse(data)
	file := filepath.Join(watch, "dropped.torrent")
	os.WriteFile(file, data, 0o644)
	old := time.Now().Add(-time.Minute)
	os.Chtimes(file, old, old)
	h.server.automation.Tick(context.Background())
	row := h.waitTorrent(info.Hash)
	if row.Label != "tv" || row.Tags != "auto" {
		t.Fatalf("row label %q tags %q", row.Label, row.Tags)
	}
	if _, err := os.Stat(filepath.Join(watch, ".added", "dropped.torrent")); err != nil {
		t.Fatal("the file should move to .added")
	}
	if !strings.Contains(h.logs.String(), "watch_folder="+watch) {
		t.Fatal("the add should be audited")
	}
	found := false
	for _, e := range h.server.daemon.engine.Events("") {
		found = found || strings.Contains(e.Message, "Added dropped.torrent from the watched folder")
	}
	if !found {
		t.Fatal("no event for the add")
	}
}

func TestWatchAutoToolsPreviewAndImport(t *testing.T) {
	root := t.TempDir()
	h := newHarness(t, 1, func(c *config.Config) { c.DownloadRoots = []string{root} })
	watch, incoming, completed := filepath.Join(root, "drop"), filepath.Join(root, "incoming"), filepath.Join(root, "done")
	rule := fmt.Sprintf(`{"path":%q,"destination":%q,"completedDestination":%q,"start":false,"recursive":true,"mirrorPath":true,"labelFromPath":true}`, watch, incoming, completed)
	sample := filepath.Join("TV", "Series", "episode.torrent")
	preview := h.post("/api/v1/watch-folders/preview", fmt.Sprintf(`{"folder":%s,"relativePath":%q}`, rule, sample))
	if preview.status != 200 {
		t.Fatalf("preview = %d %s", preview.status, preview.body)
	}
	conforms(t, "WatchRoute", preview.body)
	var route protocol.WatchRoute
	preview.decode(t, &route)
	if route.Label != "TV/Series" || route.Destination != filepath.Join(incoming, "TV", "Series") || route.CompletedDestination != filepath.Join(completed, "TV", "Series") {
		t.Fatalf("route = %+v", route)
	}
	if _, err := os.Stat(watch); !os.IsNotExist(err) {
		t.Fatalf("preview created the watch folder: %v", err)
	}
	if got := h.post("/api/v1/watch-folders/preview", fmt.Sprintf(`{"folder":%s,"relativePath":"../escape.torrent"}`, rule)); got.status != 400 {
		t.Fatalf("traversal preview = %d", got.status)
	}
	if got := h.put("/api/v1/watch-folders", fmt.Sprintf(`{"folders":[%s]}`, rule)); got.status != 200 {
		t.Fatalf("save = %d %s", got.status, got.body)
	}

	data := torrentBytes(t, "episode", 2000)
	info, err := torrentfile.Parse(data)
	if err != nil {
		t.Fatal(err)
	}
	path := filepath.Join(watch, sample)
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, data, 0o644); err != nil {
		t.Fatal(err)
	}
	old := time.Now().Add(-time.Minute)
	if err := os.Chtimes(path, old, old); err != nil {
		t.Fatal(err)
	}
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	ticked := make(chan struct{})
	go func() { h.server.automation.Tick(ctx); close(ticked) }()
	select {
	case <-ticked:
	case <-ctx.Done():
		t.Fatal("watch evaluation didn't finish")
	}
	row := h.waitTorrent(info.Hash)
	if row.Directory != route.Destination || row.Label != route.Label {
		t.Fatalf("rTorrent got directory %q and label %q", row.Directory, row.Label)
	}
	client, err := h.server.daemon.Client(ctx)
	if err != nil {
		t.Fatal(err)
	}
	if move, err := client.Call(ctx, "d.custom", row.Hash, "rstorrent.move_to"); err != nil || move != route.CompletedDestination {
		t.Fatalf("completion destination = %v, %v", move, err)
	}
	if _, err := os.Stat(filepath.Join(watch, ".added", sample)); err != nil {
		t.Fatal(err)
	}
	reply := h.get("/api/v1/watch-folders/history")
	conforms(t, "WatchHistory", reply.body)
	var history protocol.WatchHistory
	reply.decode(t, &history)
	if len(history.Imports) != 1 || history.Imports[0].Status != "added" || history.Imports[0].WatchRoute != route {
		t.Fatalf("history = %+v", history)
	}
	persisted, err := openState(h.server.state.path)
	if err != nil || len(persisted.data.WatchHistory) != 1 {
		t.Fatalf("history not persisted: %v", err)
	}
}

func TestWatchAutoToolsCompletesAndMovesOnStockRtorrent(t *testing.T) {
	h := newManagedHarness(t)
	watch := filepath.Join(h.downloads, "watch")
	incoming := filepath.Join(h.downloads, "incomplete")
	completed := filepath.Join(h.downloads, "completed")
	const name = "watch-episode"
	const relative = "TV/Series"
	staging := filepath.Join(incoming, relative)
	drop := filepath.Join(watch, relative)
	for _, dir := range []string{staging, drop} {
		if err := os.MkdirAll(dir, 0o755); err != nil {
			t.Fatal(err)
		}
	}
	data := []byte("a watched torrent that rTorrent can hash and move")
	if err := os.WriteFile(filepath.Join(staging, name), data, 0o644); err != nil {
		t.Fatal(err)
	}
	body := fmt.Sprintf(`{"folders":[{"path":%q,"destination":%q,"completedDestination":%q,"start":true,"recursive":true,"mirrorPath":true,"labelFromPath":true}]}`, watch, incoming, completed)
	if reply := h.put("/api/v1/watch-folders", body); reply.status != 200 {
		t.Fatalf("save watch rule: %d %s", reply.status, reply.body)
	}
	torrent, hash := realTorrent(name, data)
	source := filepath.Join(drop, name+".torrent")
	if err := os.WriteFile(source, torrent, 0o644); err != nil {
		t.Fatal(err)
	}
	old := time.Now().Add(-time.Minute)
	if err := os.Chtimes(source, old, old); err != nil {
		t.Fatal(err)
	}
	h.server.automation.Tick(t.Context())
	client, err := h.server.daemon.Client(t.Context())
	if err != nil {
		t.Fatal(err)
	}
	target := filepath.Join(completed, relative, name)
	deadline := time.Now().Add(10 * time.Second)
	for {
		got, err := os.ReadFile(target)
		if err == nil && string(got) == string(data) {
			break
		}
		if time.Now().After(deadline) {
			dir, _ := client.Call(t.Context(), "d.directory", hash)
			move, _ := client.Call(t.Context(), "d.custom", hash, "rstorrent.move_error")
			t.Fatalf("rTorrent didn't move watched torrent to %s (directory %v, move error %v): %v\n%s", target, dir, move, err, h.logs.String())
		}
		time.Sleep(100 * time.Millisecond)
	}
	if _, err := os.Stat(filepath.Join(watch, ".added", relative, name+".torrent")); err != nil {
		t.Fatal(err)
	}
}
