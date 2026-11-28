package torrentfile

import (
	"bytes"
	"crypto/sha1"
	"encoding/hex"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// build makes a .torrent with the given files; a single entry named like
// the torrent makes a single-file torrent.
func build(t *testing.T, name string, lengths map[string]int64, private bool) []byte {
	t.Helper()
	info := Dict{Keys: []string{"name", "piece length"}, Values: []Value{name, int64(16384)}}
	var total int64
	if len(lengths) == 1 && lengths[name] > 0 {
		total = lengths[name]
		info.Keys, info.Values = append(info.Keys, "length"), append(info.Values, total)
	} else {
		var files []Value
		for path, length := range lengths {
			var parts []Value
			for _, p := range strings.Split(path, "/") {
				parts = append(parts, []byte(p))
			}
			files = append(files, Dict{Keys: []string{"length", "path"}, Values: []Value{length, parts}})
			total += length
		}
		info.Keys, info.Values = append(info.Keys, "files"), append(info.Values, files)
	}
	pieces := (total + 16383) / 16384
	info.Keys, info.Values = append(info.Keys, "pieces"), append(info.Values, bytes.Repeat([]byte{1}, int(pieces)*20))
	if private {
		info.Keys, info.Values = append(info.Keys, "private"), append(info.Values, int64(1))
	}
	doc := Dict{Keys: []string{"announce", "announce-list", "info"}, Values: []Value{
		"udp://a.example/announce",
		[]Value{[]Value{[]byte("udp://a.example/announce")}, []Value{[]byte("https://b.example/announce")}},
		info,
	}}
	data, err := Encode(doc)
	if err != nil {
		t.Fatal(err)
	}
	return data
}

func TestParseSingleAndMulti(t *testing.T) {
	data := build(t, "debian.iso", map[string]int64{"debian.iso": 40000}, true)
	torrent, err := Parse(data)
	if err != nil {
		t.Fatal(err)
	}
	doc, _ := Decode(data)
	_, raw, _ := doc.(Dict).Get("info")
	sum := sha1.Sum(raw)
	if torrent.Hash != strings.ToUpper(hex.EncodeToString(sum[:])) || torrent.Name != "debian.iso" || torrent.MultiFile ||
		!torrent.Private || torrent.Pieces != 3 || len(torrent.Trackers) != 2 {
		t.Fatalf("single: %+v", torrent)
	}
	multi, err := Parse(build(t, "set", map[string]int64{"a/b.txt": 5, "c.txt": 7}, false))
	if err != nil || !multi.MultiFile || len(multi.Files) != 2 || multi.Files[0].Path[0] != "set" {
		t.Fatalf("multi: %+v %v", multi, err)
	}
}

func TestParseRejectsBadInput(t *testing.T) {
	good := string(build(t, "x", map[string]int64{"x": 10}, false))
	for name, data := range map[string]string{
		"empty":        "",
		"not a dict":   "i5e",
		"no info":      "d8:announce3:urle",
		"trailing":     good + "x",
		"leading zero": "di05ee",
		"short string": "d4:info5:abce",
		"deep":         strings.Repeat("l", 100) + strings.Repeat("e", 100),
		"unsafe name":  strings.Replace(good, "4:name1:x", "4:name2:..", 1),
		"bad pieces":   strings.Replace(good, "6:pieces20:", "6:pieces19:", 1),
	} {
		if _, err := Parse([]byte(data)); err == nil {
			t.Errorf("%s: parsed", name)
		}
	}
	traversal := build(t, "set", map[string]int64{"../evil": 5}, false)
	if _, err := Parse(traversal); err == nil || !strings.Contains(err.Error(), "unsafe") {
		t.Errorf("path traversal: %v", err)
	}
}

func TestMagnets(t *testing.T) {
	hash := "C12FE1C06BBA254A9DC9F519B335AA7C1367A88A"
	for link, want := range map[string]string{
		"magnet:?xt=urn:btih:" + strings.ToLower(hash) + "&dn=Debian&tr=udp%3A%2F%2Ft.example": hash,
		"magnet:?xt=urn:btih:YEX6DQDLXISUVHOJ6UM3GNNKPQJWPKEK":                                 hash,
		"magnet:?xt=urn:btmh:1220" + strings.Repeat("ab", 32):                                  "",
	} {
		m, err := ParseMagnet(link)
		if err != nil || m.Hash != want {
			t.Errorf("%s: %+v %v", link, m, err)
		}
	}
	m, _ := ParseMagnet("magnet:?xt=urn:btih:" + hash + "&dn=Debian&tr=udp%3A%2F%2Ft.example")
	if m.Name != "Debian" || len(m.Trackers) != 1 || m.Trackers[0] != "udp://t.example" {
		t.Errorf("fields: %+v", m)
	}
	for _, bad := range []string{"http://x", "magnet:?dn=x", "magnet:?xt=urn:btih:123", "magnet:?xt=urn:btih:" + strings.Repeat("g", 40), "magnet:?xt=urn:btmh:1220ab"} {
		if _, err := ParseMagnet(bad); err == nil {
			t.Errorf("%s: accepted", bad)
		}
	}
}

func TestFastResume(t *testing.T) {
	dir := t.TempDir()
	data := build(t, "set", map[string]int64{"a.bin": 20000, "sub/b.bin": 100}, false)
	torrent, _ := Parse(data)
	if _, err := torrent.WithFastResume(dir); err == nil {
		t.Fatal("missing files must refuse")
	}
	os.MkdirAll(filepath.Join(dir, "set", "sub"), 0o755)
	os.WriteFile(filepath.Join(dir, "set", "a.bin"), make([]byte, 20000), 0o644)
	os.WriteFile(filepath.Join(dir, "set", "sub", "b.bin"), make([]byte, 99), 0o644)
	if _, err := torrent.WithFastResume(dir); err == nil || !strings.Contains(err.Error(), "has 99 bytes") {
		t.Fatalf("wrong size: %v", err)
	}
	os.WriteFile(filepath.Join(dir, "set", "sub", "b.bin"), make([]byte, 100), 0o644)
	resumed, err := torrent.WithFastResume(dir)
	if err != nil {
		t.Fatal(err)
	}
	again, err := Parse(resumed)
	if err != nil || again.Hash != torrent.Hash {
		t.Fatalf("resume data changed the info hash: %v", err)
	}
	if !bytes.Contains(resumed, []byte("17:libtorrent_resume")) || !bytes.Contains(resumed, []byte("8:bitfieldi2e")) {
		t.Fatalf("no resume data: %q", resumed[len(resumed)-120:])
	}
}

func FuzzParse(f *testing.F) {
	f.Add([]byte("d4:infod4:name1:x12:piece lengthi16384e6:pieces20:aaaaaaaaaaaaaaaaaaaa6:lengthi1eee"))
	f.Fuzz(func(t *testing.T, data []byte) {
		Parse(data)
	})
}
