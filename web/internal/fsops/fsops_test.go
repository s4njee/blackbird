package fsops

import (
	"os"
	"path/filepath"
	"strings"
	"syscall"
	"testing"
)

func write(t *testing.T, path string, size int) {
	t.Helper()
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, make([]byte, size), 0o644); err != nil {
		t.Fatal(err)
	}
}

func TestGuard(t *testing.T) {
	root := t.TempDir()
	outside := t.TempDir()
	write(t, filepath.Join(root, "iso", "a.iso"), 10)
	write(t, filepath.Join(outside, "secret"), 1)
	os.Symlink(outside, filepath.Join(root, "escape"))
	roots := NewRoots([]string{root})

	if got, err := roots.Guard(filepath.Join(root, "iso", "a.iso"), nil); err != nil || !strings.HasSuffix(got, "a.iso") {
		t.Fatalf("plain path: %q %v", got, err)
	}
	for path, want := range map[string]string{
		root:                                    "download root itself",
		outside:                                 "outside",
		filepath.Join(root, "escape", "secret"): "outside",
		filepath.Join(root, "..", filepath.Base(outside)): "outside",
		"relative/path": "absolute",
	} {
		if _, err := roots.Guard(path, nil); err == nil || !strings.Contains(err.Error(), want) {
			t.Errorf("Guard(%s) = %v, want %q", path, err, want)
		}
	}
	// Shared data: the same folder, a parent, or a child of another torrent's data.
	for _, other := range []string{filepath.Join(root, "iso"), filepath.Join(root, "iso", "a.iso"), root} {
		if _, err := roots.Guard(filepath.Join(root, "iso"), []string{other}); err == nil || !strings.Contains(err.Error(), "shared") {
			t.Errorf("shared with %s: %v", other, err)
		}
	}
	if _, err := roots.Guard(filepath.Join(root, "iso"), []string{filepath.Join(root, "isolated")}); err != nil {
		t.Errorf("a sibling with a common prefix is not shared: %v", err)
	}
	if _, err := (Roots{}).Guard(filepath.Join(root, "iso"), nil); err != ErrNoRoots {
		t.Errorf("no roots: %v", err)
	}
	home, _ := os.UserHomeDir()
	if _, err := NewRoots([]string{filepath.Dir(home)}).Guard(home, nil); err == nil || !strings.Contains(err.Error(), "home") {
		t.Errorf("home: %v", err)
	}
}

func TestMoveRenameAndCopy(t *testing.T) {
	root := t.TempDir()
	write(t, filepath.Join(root, "old", "set", "a.bin"), 3<<20)
	write(t, filepath.Join(root, "old", "set", "sub", "b.bin"), 100)
	moved, err := Move(filepath.Join(root, "old", "set"), filepath.Join(root, "new"), nil)
	if err != nil || moved != filepath.Join(root, "new", "set") || Exists(filepath.Join(root, "old", "set")) {
		t.Fatalf("rename: %q %v", moved, err)
	}
	if _, err := Move(filepath.Join(root, "new", "set"), filepath.Join(root, "new"), nil); err == nil {
		t.Fatal("moving onto itself must fail")
	}

	// Across filesystems the data is copied, checked and the source removed.
	rename = func(string, string) error { return &os.LinkError{Op: "rename", Err: syscall.EXDEV} }
	defer func() { rename = os.Rename }()
	var reported int64
	moved, err = Move(filepath.Join(root, "new", "set"), filepath.Join(root, "other"), func(copied, total int64) { reported = total })
	if err != nil || Exists(filepath.Join(root, "new", "set")) {
		t.Fatalf("copy move: %v", err)
	}
	if info, err := os.Stat(filepath.Join(moved, "a.bin")); err != nil || info.Size() != 3<<20 {
		t.Fatalf("copied file: %v", err)
	}
	_ = reported

	// A failed copy leaves the source and removes the partial target.
	write(t, filepath.Join(root, "bad", "x.bin"), 10)
	os.Chmod(filepath.Join(root, "bad", "x.bin"), 0)
	defer os.Chmod(filepath.Join(root, "bad", "x.bin"), 0o644)
	if os.Geteuid() != 0 {
		if _, err := Move(filepath.Join(root, "bad"), filepath.Join(root, "dest"), nil); err == nil || !strings.Contains(err.Error(), "nothing was moved") {
			t.Fatalf("failed copy: %v", err)
		}
		if !Exists(filepath.Join(root, "bad", "x.bin")) || Exists(filepath.Join(root, "dest", "bad")) {
			t.Fatal("a failed copy must leave the source and clean up")
		}
	}
}

func TestRemoveAndTrash(t *testing.T) {
	root, trash := t.TempDir(), t.TempDir()
	write(t, filepath.Join(root, "a", "f"), 1)
	if err := Remove(filepath.Join(root, "a"), trash); err != nil || Exists(filepath.Join(root, "a")) {
		t.Fatalf("trash: %v", err)
	}
	entries, _ := os.ReadDir(trash)
	if len(entries) != 1 || !strings.HasSuffix(entries[0].Name(), "-a") {
		t.Fatalf("trash contents %v", entries)
	}
	write(t, filepath.Join(root, "b"), 1)
	if err := Remove(filepath.Join(root, "b"), ""); err != nil || Exists(filepath.Join(root, "b")) {
		t.Fatalf("delete: %v", err)
	}
}

func TestCompleteAndTraversal(t *testing.T) {
	root := t.TempDir()
	outside := t.TempDir()
	for _, dir := range []string{"iso", "isos", "kernel", ".hidden"} {
		os.MkdirAll(filepath.Join(root, dir), 0o755)
	}
	write(t, filepath.Join(root, "file.iso"), 1)
	os.Symlink(outside, filepath.Join(root, "isolink"))
	roots := NewRoots([]string{root})

	got, err := roots.Complete(filepath.Join(root, "is"), 50)
	if err != nil || len(got) != 2 || !strings.HasSuffix(got[0], "/iso") || !strings.HasSuffix(got[1], "/isos") {
		t.Fatalf("complete: %v %v (files, hidden dirs and links out are skipped)", got, err)
	}
	all, _ := roots.Complete(root+"/", 50)
	if len(all) != 3 {
		t.Fatalf("children: %v", all)
	}
	if got, _ := roots.Complete("", 50); len(got) != 1 {
		t.Fatalf("empty prefix lists the roots: %v", got)
	}
	if got, err := roots.Complete(root[:len(root)-2], 50); err != nil || len(got) != 1 {
		t.Fatalf("a root prefix: %v %v", got, err)
	}
	// Outside the roots nothing is listed; at most a root is suggested.
	for _, bad := range []string{filepath.Join(root, "..") + "/", outside + "/", "/etc/", "relative"} {
		got, err := roots.Complete(bad, 50)
		for _, path := range got {
			if path != roots.List()[0] {
				t.Errorf("Complete(%s) revealed %s", bad, path)
			}
		}
		if err == nil && len(got) == 0 {
			t.Errorf("Complete(%s) returned nothing without an error", bad)
		}
	}
}
