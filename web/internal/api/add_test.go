package api

import (
	"bytes"
	"crypto/sha1"
	"encoding/hex"
	"fmt"
	"mime/multipart"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"blackbird/web/internal/config"
	"blackbird/web/internal/engine"
	"blackbird/web/internal/torrentfile"
	"blackbird/web/protocol"
)

// realTorrent builds a single-file .torrent for data with correct piece hashes.
func realTorrent(name string, data []byte) ([]byte, string) {
	const pieceLength = 16384
	const tracker = "http://127.0.0.1:9/announce"
	var pieces []byte
	for start := 0; start < len(data); start += pieceLength {
		sum := sha1.Sum(data[start:min(start+pieceLength, len(data))])
		pieces = append(pieces, sum[:]...)
	}
	info := fmt.Sprintf("d6:lengthi%de4:name%d:%s12:piece lengthi%de6:pieces%d:%se", len(data), len(name), name, pieceLength, len(pieces), pieces)
	sum := sha1.Sum([]byte(info))
	return []byte(fmt.Sprintf("d8:announce%d:%s4:info%se", len(tracker), tracker, info)), strings.ToUpper(hex.EncodeToString(sum[:]))
}

// torrentBytes builds a single-file .torrent of size bytes.
func torrentBytes(t *testing.T, name string, size int64, trackers ...string) []byte {
	t.Helper()
	pieces := (size + 16383) / 16384
	info := torrentfile.Dict{
		Keys:   []string{"length", "name", "piece length", "pieces"},
		Values: []torrentfile.Value{size, name, int64(16384), bytes.Repeat([]byte{7}, int(pieces)*20)},
	}
	doc := torrentfile.Dict{Keys: []string{"info"}, Values: []torrentfile.Value{info}}
	if len(trackers) > 0 {
		var list []torrentfile.Value
		for _, tracker := range trackers {
			list = append(list, []torrentfile.Value{[]byte(tracker)})
		}
		doc.Keys, doc.Values = append([]string{"announce", "announce-list"}, doc.Keys...), append([]torrentfile.Value{trackers[0], list}, doc.Values...)
	}
	data, err := torrentfile.Encode(doc)
	if err != nil {
		t.Fatal(err)
	}
	return data
}

func (h *harness) upload(options string, files map[string][]byte) response {
	h.t.Helper()
	var body bytes.Buffer
	form := multipart.NewWriter(&body)
	if options != "" {
		part, _ := form.CreateFormField("options")
		part.Write([]byte(options))
	}
	for name, data := range files {
		part, _ := form.CreateFormFile("files", name)
		part.Write(data)
	}
	form.Close()
	return h.do(http.MethodPost, "/api/v1/torrents", &body, func(r *http.Request) {
		r.Header.Set("Content-Type", form.FormDataContentType())
	})
}

func addResult(t *testing.T, r response) protocol.AddResult {
	t.Helper()
	if r.status != 200 {
		t.Fatalf("add = %d %s", r.status, r.body)
	}
	var result protocol.AddResult
	r.decode(t, &result)
	return result
}

func (h *harness) torrent(hash string) (engine.Torrent, bool) {
	return h.server.daemon.engine.Torrent(hash)
}

func (h *harness) waitTorrent(hash string) engine.Torrent {
	h.t.Helper()
	h.waitFor(func(engine.Snapshot) bool {
		row, ok := h.torrent(hash)
		return ok && row.Flags.Has(engine.HasStatic) // name, label and directory polled
	})
	row, _ := h.torrent(hash)
	return row
}

func TestAddMagnetsAndLines(t *testing.T) {
	h := newHarness(t, 2, nil)
	hash := strings.Repeat("AB", 20)
	result := addResult(t, h.post("/api/v1/torrents", fmt.Sprintf(`{"uris":[
		"magnet:?xt=urn:btih:%s&dn=Example",
		"ftp://nope",
		"",
		"magnet:?xt=urn:btih:123"
	],"options":{"label":"iso","topOfQueue":true}}`, strings.ToLower(hash))))
	if len(result.Accepted) != 1 || len(result.Failed) != 2 {
		t.Fatalf("result %+v", result)
	}
	if result.Failed[0].Fault != "line 2: not a magnet link or http(s) URL" || !strings.Contains(result.Failed[1].Fault, "40 hex or 32 base32") {
		t.Fatalf("faults %+v", result.Failed)
	}
	row := h.waitTorrent(hash)
	if row.Label != "iso" || row.QueuePosition != (engine.OptionalUint32{Value: 0, Valid: true}) || row.AddedAt == 0 {
		t.Fatalf("magnet row %+v", row.StaticRow)
	}

	for body, want := range map[string]string{
		`{"uris":[],"options":{}}`: "1 to 100 links",
		`{"uris":["magnet:?xt=urn:btih:` + hash + `"],"options":{"sequential":true}}`:      "no sequential",
		`{"uris":["magnet:?xt=urn:btih:` + hash + `"],"options":{"directory":"relative"}}`: "absolute",
		`{"uris":["x"],"options":{"bogus":1}}`:                                             "unknown field",
	} {
		if r := h.post("/api/v1/torrents", body); r.status != 400 || !strings.Contains(string(r.body), want) {
			t.Errorf("%s: %d %s", body, r.status, r.body)
		}
	}
}

func TestAddUploadsDuplicatesAndMerge(t *testing.T) {
	h := newHarness(t, 2, nil)
	data := torrentBytes(t, "fresh.iso", 50000, "udp://one.example/announce")
	info, _ := torrentfile.Parse(data)
	result := addResult(t, h.upload(`{"directory":"/downloads/iso","start":false}`, map[string][]byte{
		"fresh.torrent":  data,
		"broken.torrent": []byte("not bencode"),
		"huge.torrent":   bytes.Repeat([]byte("x"), maxTorrentBytes+1),
	}))
	faults := map[string]string{}
	for _, f := range result.Failed {
		faults[f.Source] = f.Fault
	}
	if len(result.Accepted) != 1 || result.Accepted[0] != "fresh.torrent" ||
		!strings.Contains(faults["broken.torrent"], "not a valid .torrent") || !strings.Contains(faults["huge.torrent"], "larger than 10 MiB") {
		t.Fatalf("result %+v", result)
	}
	row := h.waitTorrent(info.Hash)
	if row.Name != "fresh.iso" || !strings.HasPrefix(row.Directory, "/downloads/iso") {
		t.Fatalf("uploaded row %+v", row.StaticRow)
	}

	// The same torrent again, with one more tracker: refused but merged.
	again := torrentBytes(t, "fresh.iso", 50000, "udp://one.example/announce", "udp://two.example/announce")
	result = addResult(t, h.upload(`{"mergeTrackers":true}`, map[string][]byte{"again.torrent": again}))
	if len(result.Failed) != 1 || !strings.Contains(result.Failed[0].Fault, "already added as fresh.iso; added 1 new trackers") {
		t.Fatalf("duplicate %+v", result)
	}
	result = addResult(t, h.upload("", map[string][]byte{"a.torrent": data, "b.torrent": data}))
	if len(result.Failed) != 2 || !strings.Contains(result.Failed[0].Fault, "already added") || !strings.Contains(result.Failed[1].Fault, "already added") {
		t.Fatalf("repeat %+v", result)
	}
	if !strings.Contains(h.logs.String(), "action=add") {
		t.Fatal("adds must be audited")
	}
}

func TestAddURLsAndSSRF(t *testing.T) {
	data := torrentBytes(t, "fetched.iso", 30000)
	info, _ := torrentfile.Parse(data)
	files := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) { w.Write(data) }))
	defer files.Close()

	guarded := newHarness(t, 1, nil)
	result := addResult(t, guarded.post("/api/v1/torrents", `{"uris":["`+files.URL+`/a.torrent"],"options":{}}`))
	if len(result.Failed) != 1 || !strings.Contains(result.Failed[0].Fault, "private, loopback or link-local") {
		t.Fatalf("SSRF guard %+v", result)
	}

	open := newHarness(t, 1, func(c *config.Config) { c.Fetch.AllowPrivate = true })
	result = addResult(t, open.post("/api/v1/torrents", `{"uris":["`+files.URL+`/a.torrent"],"options":{}}`))
	if len(result.Accepted) != 1 {
		t.Fatalf("allowed fetch %+v", result)
	}
	open.waitTorrent(info.Hash)
}

func TestAddSkipHashCheck(t *testing.T) {
	root := t.TempDir()
	data := torrentBytes(t, "present.bin", 20000)
	info, _ := torrentfile.Parse(data)

	noRoots := newHarness(t, 1, nil)
	result := addResult(t, noRoots.upload(`{"skipHashCheck":true,"directory":"`+root+`"}`, map[string][]byte{"p.torrent": data}))
	if len(result.Failed) != 1 || !strings.Contains(result.Failed[0].Fault, "download_roots") {
		t.Fatalf("without roots %+v", result)
	}

	h := newHarness(t, 1, func(c *config.Config) { c.DownloadRoots = []string{root} })
	result = addResult(t, h.upload(`{"skipHashCheck":true,"directory":"`+root+`"}`, map[string][]byte{"p.torrent": data}))
	if len(result.Failed) != 1 || !strings.Contains(result.Failed[0].Fault, "missing") {
		t.Fatalf("missing data %+v", result)
	}
	os.WriteFile(filepath.Join(root, "present.bin"), make([]byte, 20000), 0o644)
	result = addResult(t, h.upload(`{"skipHashCheck":true,"directory":"`+root+`"}`, map[string][]byte{"p.torrent": data}))
	if len(result.Accepted) != 1 {
		t.Fatalf("present data %+v", result)
	}
	h.waitTorrent(info.Hash)
	magnet := addResult(t, h.post("/api/v1/torrents", `{"uris":["magnet:?xt=urn:btih:`+strings.Repeat("C", 40)+`"],"options":{"skipHashCheck":true}}`))
	if len(magnet.Failed) != 1 || !strings.Contains(magnet.Failed[0].Fault, "needs a .torrent") {
		t.Fatalf("magnet skip %+v", magnet)
	}
}

func TestAddReportsTorrentsRtorrentDidntCreate(t *testing.T) {
	h := newHarness(t, 1, nil)
	h.patch("/api/v1/settings", `{"values":{"dht.mode":"disable"}}`)
	hash := strings.Repeat("ab", 20)
	result := addResult(t, h.post("/api/v1/torrents", `{"uris":["magnet:?xt=urn:btih:`+hash+`&dn=no-tracker"]}`))
	if len(result.Failed) != 1 || !strings.Contains(result.Failed[0].Fault, "needs DHT, or a tracker") {
		t.Fatalf("trackerless magnet with DHT off: %+v", result)
	}
	result = addResult(t, h.post("/api/v1/torrents", `{"uris":["magnet:?xt=urn:btih:`+hash+`&dn=tracked&tr=http%3A%2F%2Ftracker.invalid%2Fannounce"]}`))
	if len(result.Accepted) != 1 {
		t.Fatalf("with a tracker: %+v", result)
	}
}
