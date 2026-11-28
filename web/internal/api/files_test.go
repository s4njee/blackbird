package api

import (
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"rstorrent/web/internal/config"
	"rstorrent/web/internal/engine"
	"rstorrent/web/internal/torrentfile"
	"rstorrent/web/protocol"
)

// addFile adds a single-file torrent stopped in dir and writes its data.
func (h *harness) addFile(name, dir string, size int) string {
	h.t.Helper()
	if err := os.MkdirAll(dir, 0o755); err != nil {
		h.t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(dir, name), make([]byte, size), 0o644); err != nil {
		h.t.Fatal(err)
	}
	return h.addTorrent(name, dir, size)
}

// addTorrent adds a single-file torrent stopped in dir without writing data.
func (h *harness) addTorrent(name, dir string, size int) string {
	h.t.Helper()
	data := torrentBytes(h.t, name, int64(size))
	info, _ := torrentfile.Parse(data)
	result := addResult(h.t, h.upload(fmt.Sprintf(`{"directory":%q,"start":false}`, dir), map[string][]byte{name + ".torrent": data}))
	if len(result.Accepted) != 1 {
		h.t.Fatalf("add %s: %+v", name, result)
	}
	row := h.waitTorrent(info.Hash)
	if row.Directory != dir {
		h.t.Fatalf("%s landed in %q, not %q", name, row.Directory, dir)
	}
	return info.Hash
}

func batch(t *testing.T, r response) protocol.BatchResult {
	t.Helper()
	if r.status != 200 {
		t.Fatalf("status %d %s", r.status, r.body)
	}
	var result protocol.BatchResult
	r.decode(t, &result)
	return result
}

func exists(path string) bool {
	_, err := os.Stat(path)
	return err == nil
}

func TestRemoveWithData(t *testing.T) {
	root := t.TempDir()
	h := newHarness(t, 1, func(c *config.Config) { c.DownloadRoots = []string{root} })
	a := h.addFile("a.bin", filepath.Join(root, "iso"), 100)
	b := h.addFile("b.bin", filepath.Join(root, "iso"), 100)
	// A torrent whose data path is the folder holding a and b.
	wrapper := h.addTorrent("iso", root, 10)

	result := batch(t, h.post("/api/v1/torrents/remove", fmt.Sprintf(`{"hashes":[%q],"withData":true}`, wrapper)))
	if len(result.OK) != 0 || len(result.Failed) != 1 || !strings.Contains(result.Failed[0].Fault, "shared with another torrent") {
		t.Fatalf("shared data must be refused: %+v", result)
	}
	if _, ok := h.torrent(wrapper); !ok {
		t.Fatal("a refused torrent must stay in rtorrent")
	}
	// a's data is inside the wrapper's too, so it is refused as well…
	result = batch(t, h.post("/api/v1/torrents/remove", fmt.Sprintf(`{"hashes":[%q],"withData":true}`, a)))
	if len(result.Failed) != 1 || !strings.Contains(result.Failed[0].Fault, "shared") {
		t.Fatalf("data inside another torrent's: %+v", result)
	}
	// …until the wrapper is removed (keeping its data).
	batch(t, h.post("/api/v1/torrents/remove", fmt.Sprintf(`{"hashes":[%q],"withData":false}`, wrapper)))
	h.waitFor(func(engine.Snapshot) bool { _, ok := h.torrent(wrapper); return !ok })

	result = batch(t, h.post("/api/v1/torrents/remove", fmt.Sprintf(`{"hashes":[%q],"withData":true}`, a)))
	if len(result.OK) != 1 || exists(filepath.Join(root, "iso", "a.bin")) || !exists(filepath.Join(root, "iso", "b.bin")) {
		t.Fatalf("remove a with data: %+v", result)
	}
	h.waitFor(func(engine.Snapshot) bool { _, ok := h.torrent(a); return !ok })

	// Without data the files stay.
	result = batch(t, h.post("/api/v1/torrents/remove", fmt.Sprintf(`{"hashes":[%q],"withData":false}`, b)))
	if len(result.OK) != 1 || !exists(filepath.Join(root, "iso", "b.bin")) {
		t.Fatalf("remove b: %+v", result)
	}
	if logs := h.logs.String(); !strings.Contains(logs, "action=remove-with-data") || !strings.Contains(logs, "msg=\"removed torrent data\"") {
		t.Fatalf("audit lines missing:\n%s", logs)
	}

	noRoots := newHarness(t, 1, nil)
	if r := noRoots.post("/api/v1/torrents/remove", `{"selector":{"filter":{},"except":[]},"withData":true}`); r.status != 409 || !strings.Contains(string(r.body), "download_roots") {
		t.Fatalf("without roots: %d %s", r.status, r.body)
	}
}

func TestRemoveToTrash(t *testing.T) {
	root, trash := t.TempDir(), t.TempDir()
	h := newHarness(t, 1, func(c *config.Config) { c.DownloadRoots, c.TrashDir = []string{root}, trash })
	hash := h.addFile("keep.bin", filepath.Join(root, "x"), 10)
	result := batch(t, h.post("/api/v1/torrents/remove", fmt.Sprintf(`{"hashes":[%q],"withData":true}`, hash)))
	entries, _ := os.ReadDir(trash)
	if len(result.OK) != 1 || len(entries) != 1 || !strings.HasSuffix(entries[0].Name(), "keep.bin") {
		t.Fatalf("trash: %+v %v", result, entries)
	}
}

func (h *harness) waitEvent(hash, text string) {
	h.t.Helper()
	deadline := time.Now().Add(15 * time.Second)
	for {
		for _, event := range h.server.daemon.engine.Events(hash) {
			if strings.Contains(event.Message, text) {
				return
			}
		}
		if time.Now().After(deadline) {
			h.t.Fatalf("no %q event; have %+v", text, h.server.daemon.engine.Events(hash))
		}
		time.Sleep(25 * time.Millisecond)
	}
}

func TestMoveData(t *testing.T) {
	root := t.TempDir()
	h := newHarness(t, 1, func(c *config.Config) { c.DownloadRoots = []string{root} })
	hash := h.addFile("m.bin", filepath.Join(root, "a"), 1000)

	result := batch(t, h.post("/api/v1/torrents/move", fmt.Sprintf(`{"hashes":[%q],"directory":%q,"recheck":true}`, hash, filepath.Join(root, "b"))))
	if len(result.OK) != 1 {
		t.Fatalf("move: %+v", result)
	}
	h.waitEvent(hash, "Moved to")
	h.waitFor(func(engine.Snapshot) bool {
		row, _ := h.torrent(hash)
		return row.Directory == filepath.Join(root, "b")
	})
	if !exists(filepath.Join(root, "b", "m.bin")) || exists(filepath.Join(root, "a", "m.bin")) {
		t.Fatal("the data must have moved")
	}

	// A file already at the destination: nothing changes.
	os.MkdirAll(filepath.Join(root, "c"), 0o755)
	os.WriteFile(filepath.Join(root, "c", "m.bin"), []byte("other"), 0o644)
	batch(t, h.post("/api/v1/torrents/move", fmt.Sprintf(`{"hashes":[%q],"directory":%q}`, hash, filepath.Join(root, "c"))))
	h.waitEvent(hash, "Move failed, nothing changed")
	if row, _ := h.torrent(hash); row.Directory != filepath.Join(root, "b") || !exists(filepath.Join(root, "b", "m.bin")) {
		t.Fatalf("a failed move changed something: %q", row.Directory)
	}

	// Only rtorrent's directory changes when moveData is false.
	batch(t, h.post("/api/v1/torrents/move", fmt.Sprintf(`{"hashes":[%q],"directory":"/elsewhere","moveData":false}`, hash)))
	h.waitEvent(hash, "Moved to /elsewhere")
	if !exists(filepath.Join(root, "b", "m.bin")) {
		t.Fatal("moveData false must not touch the files")
	}

	for body, want := range map[string]string{
		fmt.Sprintf(`{"hashes":[%q],"directory":"relative"}`, hash): "absolute",
		fmt.Sprintf(`{"hashes":[%q],"directory":"/etc"}`, hash):     "outside the configured download roots",
	} {
		if r := h.post("/api/v1/torrents/move", body); r.status != 400 || !strings.Contains(string(r.body), want) {
			t.Errorf("%s: %d %s", body, r.status, r.body)
		}
	}
}

func TestCompleteEndpoint(t *testing.T) {
	root := t.TempDir()
	os.MkdirAll(filepath.Join(root, "isos"), 0o755)
	os.MkdirAll(filepath.Join(root, "kernel"), 0o755)
	h := newHarness(t, 1, func(c *config.Config) { c.DownloadRoots = []string{root} })
	var paths protocol.CompletePath
	r := h.do("GET", "/api/v1/fs/complete?path="+filepath.Join(root, "is"), nil, nil)
	r.decode(t, &paths)
	if r.status != 200 || len(paths.Paths) != 1 || paths.Paths[0] != filepath.Join(root, "isos") {
		t.Fatalf("complete: %d %s", r.status, r.body)
	}
	if r := h.do("GET", "/api/v1/fs/complete?path=/etc/", nil, nil); r.status != 400 {
		t.Fatalf("outside the roots: %d %s", r.status, r.body)
	}
	noRoots := newHarness(t, 1, nil)
	if r := noRoots.do("GET", "/api/v1/fs/complete?path=/", nil, nil); r.status != 409 {
		t.Fatalf("no roots: %d", r.status)
	}
}
