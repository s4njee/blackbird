package fsops

import (
	"errors"
	"fmt"
	"io"
	"io/fs"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"syscall"
	"time"
)

// Overlaps reports whether a and b are the same path or one contains the other.
func Overlaps(a, b string) bool {
	return a == b || strings.HasPrefix(a, b+string(filepath.Separator)) || strings.HasPrefix(b, a+string(filepath.Separator))
}

// Guard checks that path may be deleted or moved: inside a root but not a
// root itself, not a filesystem root or the home directory, and not shared
// with any of others (the data paths of torrents that stay).
func (r Roots) Guard(path string, others []string) (string, error) {
	resolved, root, err := r.Resolve(path)
	if err != nil {
		return "", err
	}
	if resolved == root {
		return "", errors.New("the path is a download root itself")
	}
	if resolved == filepath.Dir(resolved) {
		return "", errors.New("the path is a filesystem root")
	}
	if home, err := os.UserHomeDir(); err == nil && resolved == realPath(home) {
		return "", errors.New("the path is a home directory")
	}
	for _, other := range others {
		if other != "" && Overlaps(resolved, realPath(filepath.Clean(other))) {
			return "", fmt.Errorf("the data is shared with another torrent at %s", other)
		}
	}
	return resolved, nil
}

// Remove deletes path, or moves it into trashDir when that is set.
func Remove(path, trashDir string) error {
	if trashDir == "" {
		return os.RemoveAll(path)
	}
	target := filepath.Join(trashDir, time.Now().Format("20060102-150405")+"-"+filepath.Base(path))
	for i := 2; Exists(target); i++ {
		target = filepath.Join(trashDir, fmt.Sprintf("%s-%d-%s", time.Now().Format("20060102-150405"), i, filepath.Base(path)))
	}
	_, err := move(path, target, nil)
	return err
}

// Progress reports bytes copied so far when a move has to copy.
type Progress func(copied, total int64)

// Move moves src into dir, keeping its name, and returns the new path. A
// rename is tried first; across filesystems the data is copied, checked
// for size, and the source deleted. A failed copy removes what it wrote.
func Move(src, dir string, progress Progress) (string, error) {
	target := filepath.Join(dir, filepath.Base(src))
	if Exists(target) {
		return "", fmt.Errorf("%s already exists", target)
	}
	if err := os.MkdirAll(dir, 0o755); err != nil {
		return "", err
	}
	return move(src, target, progress)
}

// rename is os.Rename; tests replace it to force the copy path.
var rename = os.Rename

func move(src, target string, progress Progress) (string, error) {
	err := rename(src, target)
	if err == nil {
		return target, nil
	}
	var linkErr *os.LinkError
	if !errors.As(err, &linkErr) || !errors.Is(linkErr.Err, syscall.EXDEV) {
		return "", err
	}
	total, err := size(src)
	if err != nil {
		return "", err
	}
	copier := &copier{total: total, progress: progress}
	if err := copier.tree(src, target); err != nil {
		os.RemoveAll(target)
		return "", fmt.Errorf("copying failed, nothing was moved: %w", err)
	}
	if got, err := size(target); err != nil || got != total {
		os.RemoveAll(target)
		return "", fmt.Errorf("the copy has %d of %d bytes, nothing was moved", got, total)
	}
	if err := os.RemoveAll(src); err != nil {
		return target, fmt.Errorf("copied, but the old data couldn't be deleted: %w", err)
	}
	return target, nil
}

func size(path string) (int64, error) {
	var total int64
	err := filepath.WalkDir(path, func(_ string, entry fs.DirEntry, err error) error {
		if err != nil {
			return err
		}
		if entry.Type().IsRegular() {
			info, err := entry.Info()
			if err != nil {
				return err
			}
			total += info.Size()
		}
		return nil
	})
	return total, err
}

type copier struct {
	total, copied int64
	progress      Progress
	last          time.Time
}

func (c *copier) tree(src, dst string) error {
	return filepath.WalkDir(src, func(path string, entry fs.DirEntry, err error) error {
		if err != nil {
			return err
		}
		rel, _ := filepath.Rel(src, path)
		target := filepath.Join(dst, rel)
		info, err := entry.Info()
		if err != nil {
			return err
		}
		switch {
		case entry.IsDir():
			return os.MkdirAll(target, info.Mode().Perm()|0o700)
		case entry.Type()&fs.ModeSymlink != 0:
			link, err := os.Readlink(path)
			if err != nil {
				return err
			}
			return os.Symlink(link, target)
		case entry.Type().IsRegular():
			return c.file(path, target, info)
		}
		return nil // sockets and devices are not torrent data
	})
}

func (c *copier) file(src, dst string, info fs.FileInfo) error {
	in, err := os.Open(src)
	if err != nil {
		return err
	}
	defer in.Close()
	out, err := os.OpenFile(dst, os.O_WRONLY|os.O_CREATE|os.O_EXCL, info.Mode().Perm())
	if err != nil {
		return err
	}
	buffer := make([]byte, 1<<20)
	for {
		n, readErr := in.Read(buffer)
		if n > 0 {
			if _, err := out.Write(buffer[:n]); err != nil {
				out.Close()
				return err
			}
			c.copied += int64(n)
			if c.progress != nil && time.Since(c.last) > time.Second {
				c.last = time.Now()
				c.progress(c.copied, c.total)
			}
		}
		if errors.Is(readErr, io.EOF) {
			break
		}
		if readErr != nil {
			out.Close()
			return readErr
		}
	}
	if err := out.Close(); err != nil {
		return err
	}
	return os.Chtimes(dst, info.ModTime(), info.ModTime())
}

// Complete lists up to limit directories for autocompleting prefix: the
// roots themselves for an empty prefix, otherwise subdirectories whose
// names start with the last path element, all inside the roots.
func (r Roots) Complete(prefix string, limit int) ([]string, error) {
	if r.Empty() {
		return nil, ErrNoRoots
	}
	if prefix == "" {
		return r.List(), nil
	}
	if !filepath.IsAbs(prefix) || strings.Contains(prefix, "\x00") {
		return nil, errors.New("the path must be absolute")
	}
	parent, partial := prefix, ""
	if !strings.HasSuffix(prefix, string(filepath.Separator)) {
		parent, partial = filepath.Dir(prefix), filepath.Base(prefix)
	}
	resolved, _, err := r.Resolve(parent)
	if err != nil {
		// A prefix of a root ("/mnt/da") completes to the matching roots.
		var roots []string
		for _, root := range r.dirs {
			if strings.HasPrefix(root, filepath.Clean(prefix)) {
				roots = append(roots, root)
			}
		}
		if len(roots) > 0 {
			return roots, nil
		}
		return nil, err
	}
	entries, err := os.ReadDir(resolved)
	if err != nil {
		return nil, err
	}
	var out []string
	for _, entry := range entries {
		if !strings.HasPrefix(entry.Name(), partial) || strings.HasPrefix(entry.Name(), ".") && !strings.HasPrefix(partial, ".") {
			continue
		}
		path := filepath.Join(resolved, entry.Name())
		if real, _, err := r.Resolve(path); err != nil || !isDir(real) {
			continue // not a directory, or a link out of the roots
		}
		out = append(out, path)
		if len(out) == limit {
			break
		}
	}
	slices.Sort(out)
	return out, nil
}

func isDir(path string) bool {
	info, err := os.Stat(path)
	return err == nil && info.IsDir()
}
