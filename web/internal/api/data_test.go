package api

import (
	"archive/zip"
	"bytes"
	"crypto/rand"
	"fmt"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"blackbird/web/internal/config"
	"blackbird/web/internal/torrentfile"
)

// multiTorrent builds a multi-file .torrent (piece hashes aren't checked).
func multiTorrent(t *testing.T, name string, files map[string]int64) []byte {
	t.Helper()
	var list []torrentfile.Value
	var total int64
	for path, size := range files {
		var parts []torrentfile.Value
		for _, p := range strings.Split(path, "/") {
			parts = append(parts, []byte(p))
		}
		list = append(list, torrentfile.Dict{Keys: []string{"length", "path"}, Values: []torrentfile.Value{size, parts}})
		total += size
	}
	pieces := (total + 16383) / 16384
	info := torrentfile.Dict{
		Keys:   []string{"files", "name", "piece length", "pieces"},
		Values: []torrentfile.Value{list, name, int64(16384), bytes.Repeat([]byte{7}, int(pieces)*20)},
	}
	data, err := torrentfile.Encode(torrentfile.Dict{Keys: []string{"info"}, Values: []torrentfile.Value{info}})
	if err != nil {
		t.Fatal(err)
	}
	return data
}

func randomFile(t *testing.T, path string, size int) []byte {
	t.Helper()
	data := make([]byte, size)
	rand.Read(data)
	os.MkdirAll(filepath.Dir(path), 0o755)
	if err := os.WriteFile(path, data, 0o644); err != nil {
		t.Fatal(err)
	}
	return data
}

// addComplete adds a torrent whose data is already in dir, so rtorrent (the
// mock) takes it as complete.
func (h *harness) addComplete(name, dir string, torrent []byte) string {
	h.t.Helper()
	info, err := torrentfile.Parse(torrent)
	if err != nil {
		h.t.Fatal(err)
	}
	result := addResult(h.t, h.upload(fmt.Sprintf(`{"directory":%q,"start":false,"skipHashCheck":true}`, dir), map[string][]byte{name + ".torrent": torrent}))
	if len(result.Accepted) != 1 {
		h.t.Fatalf("add %s: %+v", name, result)
	}
	h.waitTorrent(info.Hash)
	return info.Hash
}

func (h *harness) getWith(path string, header http.Header) response {
	h.t.Helper()
	return h.do(http.MethodGet, path, nil, func(r *http.Request) {
		for k, v := range header {
			r.Header[k] = v
		}
	})
}

func TestDownloadAFileWithRanges(t *testing.T) {
	root := t.TempDir()
	h := newHarness(t, 1, func(c *config.Config) { c.DownloadRoots = []string{root} })
	dir := filepath.Join(root, "dl")
	content := randomFile(t, filepath.Join(dir, "notes.txt"), 30_000)
	hash := h.addComplete("notes.txt", dir, torrentBytes(t, "notes.txt", 30_000))
	base := "/api/v1/torrents/" + hash + "/files/0/data"

	reply := h.get(base)
	if reply.status != 200 || !bytes.Equal(reply.body, content) {
		t.Fatalf("whole file = %d, %d bytes", reply.status, len(reply.body))
	}
	header := reply.header
	if header.Get("Cache-Control") != "no-store, private" || header.Get("Content-Disposition") != "attachment; filename*=UTF-8''notes.txt" ||
		!strings.HasPrefix(header.Get("Content-Type"), "text/plain") || header.Get("Accept-Ranges") != "bytes" {
		t.Fatalf("headers %v", header)
	}
	if r := h.get(base + "?check=1"); r.status != http.StatusNoContent || len(r.body) != 0 {
		t.Fatalf("check = %d %s", r.status, r.body)
	}
	ranged := h.getWith(base, http.Header{"Range": {"bytes=100-199"}})
	if ranged.status != http.StatusPartialContent || !bytes.Equal(ranged.body, content[100:200]) || ranged.header.Get("Content-Range") != "bytes 100-199/30000" {
		t.Fatalf("range = %d %v", ranged.status, ranged.header)
	}
	if r := h.getWith(base, http.Header{"Range": {"bytes=40000-"}}); r.status != http.StatusRequestedRangeNotSatisfiable {
		t.Fatalf("bad range = %d", r.status)
	}
	if !strings.Contains(h.logs.String(), "action=download") {
		t.Fatal("downloads must be audited")
	}
	for path, want := range map[string]int{
		"/api/v1/torrents/" + hash + "/files/1/data":  404,
		"/api/v1/torrents/" + hash + "/files/x/data":  400,
		"/api/v1/torrents/" + hash + "/files/-1/data": 400,
	} {
		if r := h.get(path); r.status != want {
			t.Errorf("%s = %d, want %d", path, r.status, want)
		}
	}

	// Not downloaded yet: refused.
	partial := torrentBytes(t, "partial.bin", 5000)
	info, _ := torrentfile.Parse(partial)
	addResult(t, h.upload(fmt.Sprintf(`{"directory":%q,"start":false}`, dir), map[string][]byte{"partial.torrent": partial}))
	h.waitTorrent(info.Hash)
	if r := h.get("/api/v1/torrents/" + info.Hash + "/files/0/data?check=1"); r.status != http.StatusConflict || !strings.Contains(string(r.body), "isn't fully downloaded") {
		t.Fatalf("incomplete = %d %s", r.status, r.body)
	}

	// A link leading outside the roots is refused.
	outside := filepath.Join(t.TempDir(), "secret")
	os.WriteFile(outside, bytes.Repeat([]byte("s"), 30_000), 0o644)
	os.Remove(filepath.Join(dir, "notes.txt"))
	os.Symlink(outside, filepath.Join(dir, "notes.txt"))
	if r := h.get(base); r.status != http.StatusForbidden {
		t.Fatalf("link outside the roots = %d %s", r.status, r.body)
	}
}

func TestDownloadAFolderAsZip(t *testing.T) {
	root := t.TempDir()
	h := newHarness(t, 1, func(c *config.Config) { c.DownloadRoots = []string{root} })
	dir := filepath.Join(root, "dl")
	files := map[string]int64{"a.txt": 1000, "sub/b.bin": 20_000, "sub/deep/c.bin": 3000, "skip.me": 500}
	contents := map[string][]byte{}
	for path, size := range files {
		contents[path] = randomFile(t, filepath.Join(dir, "album", path), int(size))
	}
	hash := h.addComplete("album", dir, multiTorrent(t, "album", files))
	// One file set to Skip stays out.
	var list []struct{ Path string }
	h.get("/api/v1/torrents/"+hash+"/files").decode(t, &list)
	for i, f := range list {
		if f.Path == "skip.me" {
			h.post("/api/v1/torrents/"+hash+"/files/priority", fmt.Sprintf(`{"indexes":[%d],"priority":"skip"}`, i))
		}
	}
	unzip := func(r response) map[string][]byte {
		t.Helper()
		if r.status != 200 || r.header.Get("Content-Type") != "application/zip" || r.header.Get("Cache-Control") != "no-store, private" {
			t.Fatalf("zip = %d %v %s", r.status, r.header, r.body[:min(200, len(r.body))])
		}
		reader, err := zip.NewReader(bytes.NewReader(r.body), int64(len(r.body)))
		if err != nil {
			t.Fatal(err)
		}
		out := map[string][]byte{}
		for _, f := range reader.File {
			if f.Method != zip.Store {
				t.Fatalf("%s is compressed", f.Name)
			}
			rc, _ := f.Open()
			out[f.Name], _ = io.ReadAll(rc)
			rc.Close()
		}
		return out
	}
	whole := unzip(h.get("/api/v1/torrents/" + hash + "/data.zip"))
	if len(whole) != 3 || !bytes.Equal(whole["album/sub/b.bin"], contents["sub/b.bin"]) || !bytes.Equal(whole["album/a.txt"], contents["a.txt"]) {
		t.Fatalf("whole torrent: %v", keys(whole))
	}
	sub := unzip(h.get("/api/v1/torrents/" + hash + "/data.zip?folder=sub"))
	if len(sub) != 2 || !bytes.Equal(sub["sub/deep/c.bin"], contents["sub/deep/c.bin"]) {
		t.Fatalf("folder: %v", keys(sub))
	}
	for query, want := range map[string]int{"?folder=../x": 400, "?folder=%2Fetc": 404, "?folder=nothing": 404} {
		if r := h.get("/api/v1/torrents/" + hash + "/data.zip" + query); r.status != want {
			t.Errorf("%s = %d, want %d", query, r.status, want)
		}
	}
}

func keys(m map[string][]byte) []string {
	var out []string
	for k := range m {
		out = append(out, k)
	}
	return out
}

func TestTorrentPathsStayInTheirFolder(t *testing.T) {
	for rel, ok := range map[string]bool{"a/b.txt": true, "../evil": false, "/etc/passwd": false, "a/../../b": false, "a/../b": true} {
		_, err := filePathIn("/data/album", rel, true)
		if (err == nil) != ok {
			t.Errorf("%q: %v", rel, err)
		}
	}
	if p, _ := filePathIn("/data/file.iso", "../../anything", false); p != "/data/file.iso" {
		t.Fatalf("single file %q", p)
	}
}

func TestDownloadsAreLimitedPerUser(t *testing.T) {
	var l downloadLimiter
	now := time.Now()
	var releases []func()
	for range maxDownloadStreams {
		release, wait := l.acquire("ann", now)
		if release == nil {
			t.Fatalf("refused early (%v)", wait)
		}
		releases = append(releases, release)
	}
	if release, wait := l.acquire("ann", now); release != nil || wait <= 0 {
		t.Fatal("a fifth stream at once should wait")
	}
	if release, _ := l.acquire("bob", now); release == nil {
		t.Fatal("another user has their own limit")
	}
	releases[0]()
	releases[0]() // releasing twice is harmless
	if release, _ := l.acquire("ann", now); release == nil {
		t.Fatal("a finished stream frees a slot")
	} else {
		release()
	}
	for _, r := range releases[1:] {
		r()
	}
	for i := 0; i < maxDownloadsAMinute-maxDownloadStreams-1; i++ {
		release, _ := l.acquire("ann", now)
		release()
	}
	if release, wait := l.acquire("ann", now.Add(time.Second)); release != nil || wait < 50*time.Second {
		t.Fatalf("over the per-minute limit: wait %v", wait)
	}
	if release, _ := l.acquire("ann", now.Add(61*time.Second)); release == nil {
		t.Fatal("the minute passed")
	}
}
