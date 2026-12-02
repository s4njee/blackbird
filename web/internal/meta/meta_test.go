package meta

import (
	"context"
	"errors"
	"os"
	"path/filepath"
	"strings"
	"sync/atomic"
	"testing"
	"time"
)

// writeTorrent copies rtorrent's layout: <dir>/<HASH>.torrent. extra holds
// bencoded top-level keys that sort between "announce" and "info".
func writeTorrent(t *testing.T, dir, hash, extra string) {
	t.Helper()
	info := "d6:lengthi30e4:name9:probe.bin12:piece lengthi16384e6:pieces20:" + strings.Repeat("\x00", 20) + "e"
	data := "d8:announce17:http://t.invalid/" + extra + "4:info" + info + "e"
	if err := os.WriteFile(filepath.Join(dir, hash+".torrent"), []byte(data), 0o600); err != nil {
		t.Fatal(err)
	}
}

const hash = "0123456789ABCDEF0123456789ABCDEF01234567"

func TestLoadReadsTheSessionCopy(t *testing.T) {
	dir := t.TempDir()
	writeTorrent(t, dir, hash, "7:comment10:W-S6 probe10:created by3:ws613:creation datei1796000000e")
	r := New(dir, nil, nil)
	info := r.Load(context.Background(), strings.ToLower(hash))
	if !info.Found || info.Comment != "W-S6 probe" || info.CreatedBy != "ws6" || info.CreationDate != 1796000000 {
		t.Fatalf("info %+v", info)
	}
	// Cached: the file can go away.
	os.Remove(filepath.Join(dir, hash+".torrent"))
	if again := r.Load(context.Background(), hash); again != info {
		t.Fatalf("not cached: %+v", again)
	}
}

func TestMissingOrBadFilesAreUnknownNotErrors(t *testing.T) {
	dir := t.TempDir()
	r := New(dir, nil, nil)
	if info := r.Load(context.Background(), hash); info.Found {
		t.Fatalf("missing file found: %+v", info)
	}
	other := "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"
	os.WriteFile(filepath.Join(dir, other+".torrent"), []byte("not bencode"), 0o600)
	if info := r.Load(context.Background(), other); info.Found {
		t.Fatalf("bad file found: %+v", info)
	}
	for _, bad := range []string{"../../etc/passwd", "", strings.Repeat("Z", 40)} {
		if info := r.Load(context.Background(), bad); info.Found {
			t.Fatalf("%q found", bad)
		}
	}
}

func TestSessionPathComesFromRtorrentWhenNotConfigured(t *testing.T) {
	dir := t.TempDir()
	writeTorrent(t, dir, hash, "7:comment2:hi")
	var asked atomic.Int32
	var fail atomic.Bool
	fail.Store(true)
	r := New("", func(context.Context) (string, error) {
		asked.Add(1)
		if fail.Load() {
			return "", errors.New("disconnected")
		}
		return dir + "/", nil
	}, nil)
	if info := r.Load(context.Background(), hash); info.Found {
		t.Fatal("found without a session folder")
	}
	fail.Store(false)
	if info := r.Load(context.Background(), hash); !info.Found || info.Comment != "hi" {
		t.Fatalf("after rtorrent answered: %+v", info)
	}
	r.Load(context.Background(), "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB")
	if asked.Load() != 2 {
		t.Fatalf("session.path asked %d times; it should be cached once known", asked.Load())
	}
}

func TestPeekNeverBlocksAndFillsInTheBackground(t *testing.T) {
	dir := t.TempDir()
	writeTorrent(t, dir, hash, "7:comment5:later")
	r := New(dir, nil, nil)
	if info := r.Peek(hash); info.Found {
		t.Fatal("peek read synchronously")
	}
	deadline := time.Now().Add(2 * time.Second)
	for !r.Peek(hash).Found {
		if time.Now().After(deadline) {
			t.Fatal("background load never finished")
		}
		time.Sleep(5 * time.Millisecond)
	}
	if r.Peek(hash).Comment != "later" {
		t.Fatalf("peek %+v", r.Peek(hash))
	}
}

func TestMissingFilesAreTriedAgainLater(t *testing.T) {
	dir := t.TempDir()
	r := New(dir, nil, nil)
	now := time.Unix(1000, 0)
	r.now = func() time.Time { return now }
	if r.Load(context.Background(), hash).Found {
		t.Fatal("found before it existed")
	}
	writeTorrent(t, dir, hash, "7:comment4:late")
	if r.Load(context.Background(), hash).Found {
		t.Fatal("retried too soon")
	}
	now = now.Add(retryMissing + time.Second)
	if info := r.Load(context.Background(), hash); !info.Found || info.Comment != "late" {
		t.Fatalf("not retried: %+v", info)
	}
}
