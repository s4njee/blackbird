package api

import (
	"context"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"blackbird/web/internal/config"
	"blackbird/web/internal/settings"
	"blackbird/web/internal/torrentfile"
	"blackbird/web/protocol"
)

func TestIncompleteFolderPlacesNewTorrents(t *testing.T) {
	root := t.TempDir()
	h := newHarness(t, 1, func(c *config.Config) { c.DownloadRoots = []string{root} })
	var result protocol.SettingsResult
	h.patch("/api/v1/settings", `{"values":{"rstorrent.incomplete_dir":"/elsewhere/incomplete"}}`).decode(t, &result)
	if len(result.Failed) != 1 || !strings.Contains(result.Failed[0].Fault, "inside a download root") {
		t.Fatalf("outside the roots: %+v", result.Failed)
	}
	incomplete, tv, movies := filepath.Join(root, "incomplete"), filepath.Join(root, "tv"), filepath.Join(root, "incomplete-movies")
	h.patch("/api/v1/settings", fmt.Sprintf(`{"values":{"rstorrent.incomplete_dir":%q}}`, incomplete)).decode(t, &result)
	if len(result.Failed) != 0 || result.Values["rstorrent.incomplete_dir"] != incomplete {
		t.Fatalf("set: %+v", result)
	}
	if r := h.patch("/api/v1/prefs", fmt.Sprintf(`{"labelPaths":{"tv":%q},"labelIncomplete":{"movies":%q}}`, tv, movies)); r.status != 200 {
		t.Fatalf("prefs = %d %s", r.status, r.body)
	}
	client, err := h.server.daemon.Client(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	add := func(name, options string) (directory, moveTo string) {
		t.Helper()
		data := torrentBytes(t, name, 1000)
		info, _ := torrentfile.Parse(data)
		if got := addResult(t, h.upload(options, map[string][]byte{name + ".torrent": data})); len(got.Accepted) != 1 {
			t.Fatalf("add %s: %+v", name, got)
		}
		row := h.waitTorrent(info.Hash)
		value, _ := client.Call(context.Background(), "d.custom", info.Hash, "rstorrent.move_to")
		moveTo, _ = value.(string)
		return row.Directory, moveTo
	}

	// No folder chosen: the incomplete folder, then the label's folder.
	if dir, to := add("show", `{"label":"tv","start":false}`); dir != incomplete || to != tv {
		t.Fatalf("label tv: %q → %q", dir, to)
	}
	// A label's own incomplete folder; it moves to rtorrent's default directory.
	if dir, to := add("film", `{"label":"movies","start":false}`); dir != movies || to != "/downloads" {
		t.Fatalf("label movies: %q → %q", dir, to)
	}
	// A folder the user chose wins, with no move.
	chosen := filepath.Join(root, "chosen")
	if dir, to := add("picked", fmt.Sprintf(`{"directory":%q,"label":"tv","start":false}`, chosen)); dir != chosen || to != "" {
		t.Fatalf("chosen: %q → %q", dir, to)
	}
	// Data already where it belongs: no detour.
	os.MkdirAll(tv, 0o755)
	os.WriteFile(filepath.Join(tv, "already"), make([]byte, 1000), 0o644)
	if dir, to := add("already", `{"label":"tv","start":false}`); dir != tv || to != "" {
		t.Fatalf("already complete: %q → %q", dir, to)
	}
	// rtorrent's move rule is installed for it.
	if has, _ := client.Call(context.Background(), "method.has_key", "", "event.download.hash_done", settings.MoveHandler); has != int64(1) {
		t.Fatal("move rule not installed")
	}
	// Off again: no detour.
	h.patch("/api/v1/settings", `{"values":{"rstorrent.incomplete_dir":""}}`)
	if dir, to := add("later", `{"label":"tv","start":false}`); dir != tv || to != "" {
		t.Fatalf("off: %q → %q", dir, to)
	}
}
