package support

import (
	"io"
	"log/slog"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"blackbird/web/protocol"
)

func TestJournalRotatesAndRestoresSanitizedEntries(t *testing.T) {
	path := filepath.Join(t.TempDir(), "system-log")
	j := Open(path)
	message := strings.Repeat("a", 1010)
	for i := 0; i < 2500; i++ {
		j.Append(protocol.SystemLogEntry{Source: "automation", Level: "error", Summary: "Watch folder import", Message: message})
	}
	log := slog.New(Capture(slog.NewTextHandler(io.Discard, nil), j))
	log.Warn("AutoExtract failed", "error", "https://user:my-secret@srv/announce?passkey=passkey-secret token=raw-secret Bearer abcdef234", "password", "hidden-attr")
	for _, file := range []string{path, path + ".1"} {
		stat, err := os.Stat(file)
		if err != nil || stat.Size() > maxFile {
			t.Fatalf("journal file is not bounded: %v %v", stat, err)
		}
		if stat.Mode().Perm() != 0600 {
			t.Fatalf("journal file mode %v", stat.Mode())
		}
	}
	rows, err := Open(path).Recent()
	if err != nil || len(rows) != Entries {
		t.Fatalf("restore got %d entries: %v", len(rows), err)
	}
	last := rows[len(rows)-1]
	if last.Level != "warn" || !strings.Contains(last.Message, "AutoExtract failed") {
		t.Fatalf("last entry %+v", last)
	}
	for _, secret := range []string{"my-secret", "passkey-secret", "raw-secret", "abcdef234", "hidden-attr"} {
		if strings.Contains(last.Message, secret) {
			t.Fatalf("retained private data %q", secret)
		}
	}
}

func TestManagedTailLabelsUntimedOutput(t *testing.T) {
	path := filepath.Join(t.TempDir(), "rtorrent.log")
	if err := os.WriteFile(path, []byte("2026-12-01T12:00:00Z connected\ncould not open layer\n"), 0600); err != nil {
		t.Fatal(err)
	}
	rows, err := Tail(path, 10, time.Now())
	if err != nil || len(rows) != 2 {
		t.Fatalf("got %+v, %v", rows, err)
	}
	if rows[0].ApproximateTime || rows[0].Source != "rtorrent" || !rows[1].ApproximateTime || rows[1].Level != "error" {
		t.Fatalf("incorrect log attribution: %+v", rows)
	}
}
