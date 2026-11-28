// Package fsops does the file operations the web console allows on torrent
// data: inside configured download roots only, never through rtorrent's
// execute commands.
package fsops

import (
	"errors"
	"os"
	"path/filepath"
	"strings"
)

// ErrNoRoots means download_roots is empty, so the server can't act on files.
var ErrNoRoots = errors.New("set download_roots in the server config to allow moving and deleting data; the server must see the same files as rtorrent")

// ErrOutsideRoots refuses a path outside every download root.
var ErrOutsideRoots = errors.New("the path is outside the configured download roots")

// Roots are the directories file operations may touch.
type Roots struct{ dirs []string }

// NewRoots takes absolute, existing directories (config.Load checks them)
// and resolves their symlinks once.
func NewRoots(dirs []string) Roots {
	resolved := make([]string, 0, len(dirs))
	for _, dir := range dirs {
		if real, err := filepath.EvalSymlinks(dir); err == nil {
			dir = real
		}
		resolved = append(resolved, filepath.Clean(dir))
	}
	return Roots{resolved}
}

func (r Roots) Empty() bool { return len(r.dirs) == 0 }

func (r Roots) List() []string { return append([]string{}, r.dirs...) }

// Resolve cleans path, resolves symlinks in the part that exists, and
// returns it with the root that contains it. A root itself is allowed.
func (r Roots) Resolve(path string) (resolved, root string, err error) {
	if r.Empty() {
		return "", "", ErrNoRoots
	}
	if !filepath.IsAbs(path) {
		return "", "", errors.New("the path must be absolute")
	}
	resolved = realPath(filepath.Clean(path))
	for _, dir := range r.dirs {
		if resolved == dir || strings.HasPrefix(resolved, dir+string(filepath.Separator)) {
			return resolved, dir, nil
		}
	}
	return "", "", ErrOutsideRoots
}

// realPath resolves symlinks in the longest existing prefix of path, so a
// link inside a root can't point a later operation outside it.
func realPath(path string) string {
	var rest []string
	for current := path; ; {
		if real, err := filepath.EvalSymlinks(current); err == nil {
			return filepath.Join(append([]string{real}, rest...)...)
		}
		parent := filepath.Dir(current)
		if parent == current {
			return path
		}
		rest = append([]string{filepath.Base(current)}, rest...)
		current = parent
	}
}

// Exists reports whether path exists, without following a final symlink.
func Exists(path string) bool {
	_, err := os.Lstat(path)
	return err == nil
}
