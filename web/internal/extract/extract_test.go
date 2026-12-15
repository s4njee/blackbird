package extract

import (
	"archive/zip"
	"bytes"
	"os"
	"os/exec"
	"path/filepath"
	"testing"
)

func makeZIP(t *testing.T, archive, entry string) {
	t.Helper()
	f, err := os.Create(archive)
	if err != nil {
		t.Fatal(err)
	}
	z := zip.NewWriter(f)
	w, err := z.Create(entry)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := w.Write([]byte("original payload")); err != nil {
		t.Fatal(err)
	}
	if err := z.Close(); err != nil {
		t.Fatal(err)
	}
	if err := f.Close(); err != nil {
		t.Fatal(err)
	}
}

func TestZIPPublication(t *testing.T) {
	if zip, _ := Available(); !zip {
		t.Skip("requires bsdtar")
	}
	source, output := t.TempDir(), t.TempDir()
	archive := filepath.Join(source, "sample.zip")
	makeZIP(t, archive, "Example/contents.txt")
	original, err := os.ReadFile(archive)
	if err != nil {
		t.Fatal(err)
	}
	volumes := []string{archive}
	destination, err := Run(t.Context(), output, []string{"example", "torrent"}, archive, volumes, "torrent-id\nsample.zip")
	if err != nil {
		t.Fatal(err)
	}
	payload, err := os.ReadFile(filepath.Join(destination, "Example", "contents.txt"))
	if err != nil || string(payload) != "original payload" {
		t.Fatalf("extracted file = %q, %v", payload, err)
	}
	if again, err := Run(t.Context(), output, []string{"example", "torrent"}, archive, volumes, "torrent-id\nsample.zip"); err != nil || again != destination {
		t.Fatalf("repeat = %q, %v", again, err)
	}
	if _, err := Run(t.Context(), output, []string{"example", "torrent"}, archive, volumes, "different-torrent\nsample.zip"); err == nil {
		t.Fatal("overwrote an existing output")
	}
	after, err := os.ReadFile(archive)
	if err != nil || !bytes.Equal(original, after) {
		t.Fatal("extraction changed the source archive")
	}
}

func TestZIPRejectsOutsidePaths(t *testing.T) {
	if zip, _ := Available(); !zip {
		t.Skip("requires bsdtar")
	}
	output := t.TempDir()
	archive := filepath.Join(t.TempDir(), "outside.zip")
	makeZIP(t, archive, "../outside.txt")
	if _, err := Run(t.Context(), output, nil, archive, []string{archive}, "outside"); err == nil {
		t.Fatal("accepted an entry outside the archive output")
	}
	items, err := os.ReadDir(output)
	if err != nil || len(items) != 0 {
		t.Fatalf("published or left staging files: %v, %v", items, err)
	}
}

func TestSplitRARPublication(t *testing.T) {
	rar, err := exec.LookPath("rar")
	if _, unrar := Available(); err != nil || !unrar {
		t.Skip("requires rar to build the fixture and unrar to extract it")
	}
	source, output := t.TempDir(), t.TempDir()
	data := bytes.Repeat([]byte("split archive payload"), 4096)
	if err := os.WriteFile(filepath.Join(source, "contents.bin"), data, 0o600); err != nil {
		t.Fatal(err)
	}
	cmd := exec.CommandContext(t.Context(), rar, "a", "-idq", "-m0", "-v16k", "sample.rar", "contents.bin")
	cmd.Dir = source
	if out, err := cmd.CombinedOutput(); err != nil {
		t.Fatalf("build RAR fixture: %v %s", err, out)
	}
	volumes, err := filepath.Glob(filepath.Join(source, "*.rar"))
	if err != nil || len(volumes) < 2 {
		t.Fatalf("split volumes: %v, %v", volumes, err)
	}
	var first string
	for _, path := range volumes {
		if _, _, ok := First(path); ok {
			if first != "" {
				t.Fatalf("two first volumes: %v", volumes)
			}
			first = path
		}
	}
	dest, err := Run(t.Context(), output, nil, first, volumes, "split")
	if err != nil {
		t.Fatal(err)
	}
	actual, err := os.ReadFile(filepath.Join(dest, "contents.bin"))
	if err != nil || !bytes.Equal(data, actual) {
		t.Fatalf("split archive extracted %d of %d bytes: %v", len(actual), len(data), err)
	}
}
