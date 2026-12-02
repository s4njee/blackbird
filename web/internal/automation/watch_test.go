package automation

import (
	"context"
	"crypto/sha1"
	"encoding/hex"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"sync"
	"testing"
	"time"

	"blackbird/web/internal/engine"
)

// torrentData builds a minimal valid single-file .torrent and its hash.
func torrentData(name string) ([]byte, string) {
	info := fmt.Sprintf("d6:lengthi1000e4:name%d:%s12:piece lengthi16384e6:pieces20:%se", len(name), name, strings.Repeat("x", 20))
	sum := sha1.Sum([]byte(info))
	return []byte("d4:info" + info + "e"), strings.ToUpper(hex.EncodeToString(sum[:]))
}

type watchHarness struct {
	t       *testing.T
	root    string
	now     time.Time
	source  *fakeSource
	log     *events
	mu      sync.Mutex
	added   []WatchFile
	fail    error
	folders []WatchFolder
	runner  *Runner
}

func newWatch(t *testing.T) *watchHarness {
	h := &watchHarness{t: t, root: t.TempDir(), now: time.Now().Add(time.Minute), source: connected(), log: &events{}}
	rule := Watch{
		Folders: func() []WatchFolder { return h.folders },
		Inside:  func(path string) bool { return strings.HasPrefix(path, h.root) },
		Add: func(_ context.Context, file WatchFile) error {
			h.mu.Lock()
			defer h.mu.Unlock()
			if h.fail != nil {
				return h.fail
			}
			h.added = append(h.added, file)
			return nil
		},
	}
	runner, err := New(h.source, &fakeExec{}, h.log.record, &memStore{}, Config{Now: func() time.Time { return h.now }}, rule)
	if err != nil {
		t.Fatal(err)
	}
	h.runner = runner
	return h
}

func (h *watchHarness) write(folder, name string, data []byte) string {
	h.t.Helper()
	path := filepath.Join(folder, name)
	os.MkdirAll(folder, 0o755)
	if err := os.WriteFile(path, data, 0o644); err != nil {
		h.t.Fatal(err)
	}
	return path
}

// tick runs the rule and returns the reasons it logged, sorted.
func (h *watchHarness) tick() []string {
	h.now = h.now.Add(10 * time.Second)
	var reasons []string
	for _, o := range h.runner.Tick(context.Background()) {
		if o.Err != nil {
			reasons = append(reasons, "error: "+o.Err.Error())
		} else {
			reasons = append(reasons, o.Reason)
		}
	}
	sort.Strings(reasons)
	return reasons
}

func names(dir string) []string {
	entries, _ := os.ReadDir(dir)
	var out []string
	for _, e := range entries {
		out = append(out, e.Name())
	}
	return out
}

func TestWatchedFoldersAddAndMoveFiles(t *testing.T) {
	h := newWatch(t)
	tv, films := filepath.Join(h.root, "watch-tv"), filepath.Join(h.root, "watch-films")
	h.folders = []WatchFolder{{Path: tv, Label: "tv", Start: true, Tags: []string{"auto"}}, {Path: films, Destination: "/data/films", Delete: true}}
	show, showHash := torrentData("show")
	h.write(tv, "show.torrent", show)
	h.write(tv, "notes.txt", []byte("ignored"))
	h.write(tv, ".hidden.torrent", show)
	magnet := "magnet:?xt=urn:btih:" + strings.Repeat("ab", 20) + "&dn=film"
	h.write(films, "film.magnet", []byte("\n  "+magnet+"\n"))

	got := h.tick()
	if len(got) != 2 || !strings.HasPrefix(got[0], "Added film.magnet from the watched folder") || !strings.Contains(got[0], "the file was deleted") ||
		!strings.Contains(got[1], "Added show.torrent") || !strings.Contains(got[1], "moved to .added") {
		t.Fatalf("first tick: %q", got)
	}
	if len(h.added) != 2 {
		t.Fatalf("added %+v", h.added)
	}
	for _, file := range h.added {
		switch file.Name {
		case "show.torrent":
			if file.Hash != showHash || file.Folder.Label != "tv" || !file.Folder.Start || string(file.Torrent) != string(show) {
				t.Fatalf("show %+v", file)
			}
		case "film.magnet":
			if file.Magnet != magnet || file.Folder.Destination != "/data/films" {
				t.Fatalf("film %+v", file)
			}
		}
	}
	if fmt.Sprint(names(tv)) != "[.added .hidden.torrent notes.txt]" || fmt.Sprint(names(filepath.Join(tv, AddedFolder))) != "[show.torrent]" || len(names(films)) != 0 {
		t.Fatalf("after: tv %v, .added %v, films %v", names(tv), names(filepath.Join(tv, AddedFolder)), names(films))
	}
	// Nothing more to do.
	if got := h.tick(); len(got) != 0 {
		t.Fatalf("second tick: %q", got)
	}

	// The same name again keeps both copies in .added.
	h.write(tv, "show.torrent", show)
	h.tick()
	if fmt.Sprint(names(filepath.Join(tv, AddedFolder))) != "[show (2).torrent show.torrent]" {
		t.Fatalf(".added %v", names(filepath.Join(tv, AddedFolder)))
	}
}

func TestWatchedFoldersSkipBadFilesOnce(t *testing.T) {
	h := newWatch(t)
	folder := filepath.Join(h.root, "watch")
	h.folders = []WatchFolder{{Path: folder}}
	h.write(folder, "broken.torrent", []byte("not bencode"))
	h.write(folder, "empty.magnet", []byte("hello"))
	outside := filepath.Join(t.TempDir(), "elsewhere.torrent")
	data, _ := torrentData("elsewhere")
	os.WriteFile(outside, data, 0o644)
	os.Symlink(outside, filepath.Join(folder, "link.torrent"))
	locked := h.write(folder, "locked.torrent", data)
	os.Chmod(locked, 0)
	readable := os.Getuid() == 0 // root reads anything

	got := h.tick()
	want := []string{"broken.torrent", "empty.magnet", "link.torrent"}
	if !readable {
		want = append(want, "locked.torrent")
	}
	if len(got) != len(want) {
		t.Fatalf("got %q", got)
	}
	for i, name := range want {
		if !strings.HasPrefix(got[i], "Skipped "+name) {
			t.Fatalf("%s: %q", name, got[i])
		}
	}
	if !strings.Contains(got[2], "leads outside the download roots") || !readable && !strings.Contains(got[3], "permission denied") {
		t.Fatalf("reasons %q", got)
	}
	// Reported once, as warnings, and left where they are.
	if again := h.tick(); len(again) != 0 {
		t.Fatalf("reported again: %q", again)
	}
	h.log.mu.Lock()
	warnings := strings.Count(strings.Join(h.log.list, "\n"), "warn  automation")
	h.log.mu.Unlock()
	if warnings != len(want) {
		t.Fatalf("%d warnings: %q", warnings, h.log.list)
	}
	if len(h.added) != 0 || len(names(folder)) != 4 {
		t.Fatalf("added %v, left %v", h.added, names(folder))
	}
	// A fixed file is a new file.
	time.Sleep(10 * time.Millisecond)
	fixed, _ := torrentData("fixed")
	h.write(folder, "broken.torrent", fixed)
	if got := h.tick(); len(got) != 1 || !strings.HasPrefix(got[0], "Added broken.torrent") {
		t.Fatalf("fixed: %q", got)
	}
}

func TestWatchedFoldersWaitForWritesRetryAndSkipDuplicates(t *testing.T) {
	h := newWatch(t)
	folder := filepath.Join(h.root, "watch")
	h.folders = []WatchFolder{{Path: folder}}
	data, hash := torrentData("fresh")
	path := h.write(folder, "fresh.torrent", data)
	// Just written: wait.
	h.now = time.Now().Add(-10 * time.Second)
	if got := h.tick(); len(got) != 0 {
		t.Fatalf("too fresh: %q", got)
	}
	h.now = time.Now().Add(time.Minute)
	// rtorrent unreachable: the runner warns once and retries later; the file stays.
	h.fail = errors.New("rtorrent is disconnected")
	if got := h.tick(); len(got) != 1 || !strings.HasPrefix(got[0], "error: rtorrent is disconnected") {
		t.Fatalf("failing: %q", got)
	}
	if _, err := os.Stat(path); err != nil {
		t.Fatal("the file must stay until it is added")
	}
	h.fail = nil
	h.now = h.now.Add(2 * time.Minute)
	if got := h.tick(); len(got) != 1 || !strings.HasPrefix(got[0], "Added fresh.torrent") {
		t.Fatalf("retried: %q", got)
	}
	// Already in rtorrent: moved aside, with a warning.
	again := h.write(folder, "again.torrent", data)
	row := engine.Torrent{}
	row.Hash = hash
	h.source.mu.Lock()
	h.source.snap.Rows = []engine.Torrent{row}
	h.source.mu.Unlock()
	if got := h.tick(); len(got) != 1 || !strings.Contains(got[0], "is already in rtorrent") {
		t.Fatalf("duplicate: %q", got)
	}
	if _, err := os.Stat(again); err == nil {
		t.Fatal("the duplicate should be moved aside")
	}
	// An unreadable folder is reported once.
	h.folders = append(h.folders, WatchFolder{Path: filepath.Join(h.root, "missing")})
	if got := h.tick(); len(got) != 1 || !strings.Contains(got[0], "can't be read") {
		t.Fatalf("missing folder: %q", got)
	}
	if got := h.tick(); len(got) != 0 {
		t.Fatalf("missing folder again: %q", got)
	}
}
