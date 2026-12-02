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
