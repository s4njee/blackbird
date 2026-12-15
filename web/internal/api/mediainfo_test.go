package api

import (
	"fmt"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"blackbird/web/internal/config"
	"blackbird/web/internal/torrentfile"
	"blackbird/web/protocol"
)

func TestFileMediaInfoOnlyInspectsACompletedFileInsideStorage(t *testing.T) {
	root := t.TempDir()
	h := newHarness(t, 0, func(c *config.Config) { c.DownloadRoots = []string{root} })
	content, err := os.ReadFile("../mediainfo/testdata/tone.wav")
	if err != nil {
		t.Fatal(err)
	}
	dir := filepath.Join(root, "dl")
	if err := os.Mkdir(dir, 0755); err != nil {
		t.Fatal(err)
	}
	file := filepath.Join(dir, "tone.wav")
	if err := os.WriteFile(file, content, 0644); err != nil {
		t.Fatal(err)
	}
	hash := h.addComplete("tone.wav", dir, torrentBytes(t, "tone.wav", int64(len(content))))
	base := "/api/v1/torrents/" + hash + "/files/"
	for _, tc := range []struct {
		index  string
		status int
	}{{"-1", 400}, {"x", 400}, {"1", 404}} {
		if reply := h.get(base + tc.index + "/media-info"); reply.status != tc.status {
			t.Fatalf("invalid index %s: %d %s", tc.index, reply.status, reply.body)
		}
	}
	partial := torrentBytes(t, "unfinished.wav", int64(len(content)))
	info, _ := torrentfile.Parse(partial)
	addResult(t, h.upload(fmt.Sprintf(`{"directory":%q,"start":false}`, dir), map[string][]byte{"unfinished.torrent": partial}))
	h.waitTorrent(info.Hash)
	if reply := h.get("/api/v1/torrents/" + info.Hash + "/files/0/media-info"); reply.status != 409 {
		t.Fatalf("incomplete: %d %s", reply.status, reply.body)
	}
	path := base + "0/media-info"
	reply := h.get(path + "?path=/ignored")
	if reply.status != http.StatusServiceUnavailable {
		if reply.status != 200 || reply.header.Get("Cache-Control") != "no-store" {
			t.Fatalf("report: %d %s", reply.status, reply.body)
		}
		conforms(t, "MediaInfo", reply.body)
		var report protocol.MediaInfo
		reply.decode(t, &report)
		if report.Name != "tone.wav" || len(report.Tracks) != 2 || report.Tracks[1].Title != "Audio 1" || !strings.Contains(string(reply.body), "8000 Hz") {
			t.Fatalf("unexpected report %+v", report)
		}
		if strings.Contains(string(reply.body), root) {
			t.Fatal("local directory appeared in the report")
		}
	} else if !strings.Contains(string(reply.body), "ffprobe") {
		t.Fatalf("dependency error: %s", reply.body)
	}
	if err := os.Remove(file); err != nil {
		t.Fatal(err)
	}
	outside := filepath.Join(t.TempDir(), "outside.wav")
	if err := os.WriteFile(outside, content, 0644); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink(outside, file); err != nil {
		t.Fatal(err)
	}
	if reply := h.get(path); reply.status != 403 {
		t.Fatalf("outside root: %d %s", reply.status, reply.body)
	}
}
