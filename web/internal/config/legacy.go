package config

import (
	"errors"
	"fmt"
	"io"
	"io/fs"
	"os"
	"path/filepath"
)

// The rename from rstorrent-web to Blackbird (plan E33.2). Settings made under
// the old name keep working: RSTORRENT_WEB_* variables are read when their
// BLACKBIRD_* names aren't set, and the old config, data and state folders are
// copied to the new ones the first time the server runs.

const (
	envPrefix    = "BLACKBIRD_"
	oldEnvPrefix = "RSTORRENT_WEB_"
	// Folder is the name of the server's config, data and state folders.
	Folder    = "blackbird"
	oldFolder = "rstorrent-web"
	// migratedMarker marks a new folder that has received the old one's files.
	migratedMarker = ".migrated-from-" + oldFolder
)

// environment reads BLACKBIRD_* variables, falling back to the old names.
type environment struct {
	renamed []string
}

// lookup returns BLACKBIRD_<suffix>, or RSTORRENT_WEB_<suffix> when only the
// old name is set, with the name it came from.
func (e *environment) lookup(suffix string) (value, name string, ok bool) {
	name = envPrefix + suffix
	if value, ok = os.LookupEnv(name); ok {
		return value, name, true
	}
	old := oldEnvPrefix + suffix
	if value, ok = os.LookupEnv(old); ok {
		e.renamed = append(e.renamed, fmt.Sprintf("%s is now %s; reading the old name for now", old, name))
		return value, old, true
	}
	return "", name, false
}

// MigrateFolders copies the server's files from its rstorrent-web folders
// (config, data and state) to its blackbird folders, and returns a line for
// each folder it copied, for the caller to print. A file already in the new
// folder is never replaced, and the old folder is left in place. Once a folder
// is done a marker file stops later copies, so a file removed from the new
// folder doesn't come back; an interrupted copy finishes on the next run.
func MigrateFolders() []string {
	var pairs [][2]string
	add := func(base string, err error) {
		if err == nil && base != "" {
			pairs = append(pairs, [2]string{filepath.Join(base, oldFolder), filepath.Join(base, Folder)})
		}
	}
	add(os.UserConfigDir())
	add(dataHome())
	add(StateHome())
	return migrateFolders(pairs)
}

func migrateFolders(pairs [][2]string) []string {
	var out []string
	seen := map[string]bool{}
	for _, pair := range pairs {
		from, to := pair[0], pair[1]
		if seen[from] {
			continue
		}
		seen[from] = true
		if info, err := os.Stat(from); err != nil || !info.IsDir() {
			continue
		}
		if _, err := os.Lstat(filepath.Join(to, migratedMarker)); err == nil {
			continue
		}
		if err := mergeFolder(from, to); err != nil {
			out = append(out, fmt.Sprintf("couldn't copy %s to %s: %v", from, to, err))
			continue
		}
		out = append(out, fmt.Sprintf("copied %s to %s (rstorrent-web is now Blackbird; the old folder is left in place)", from, to))
	}
	return out
}

// mergeFolder copies each entry of from that to doesn't have, through a
// temporary name renamed into place, then writes the marker.
func mergeFolder(from, to string) error {
	info, err := os.Stat(from)
	if err != nil {
		return err
	}
	if err := os.MkdirAll(to, info.Mode().Perm()|0o700); err != nil {
		return err
	}
	entries, err := os.ReadDir(from)
	if err != nil {
		return err
	}
	for _, entry := range entries {
		target := filepath.Join(to, entry.Name())
		if _, err := os.Lstat(target); err == nil {
			continue
		} else if !errors.Is(err, fs.ErrNotExist) {
			return err
		}
		partial := filepath.Join(to, "."+entry.Name()+".migrating")
		if err := os.RemoveAll(partial); err != nil {
			return err
		}
		if err := copyEntry(filepath.Join(from, entry.Name()), partial); err != nil {
			_ = os.RemoveAll(partial)
			return err
		}
		if err := os.Rename(partial, target); err != nil {
			return err
		}
	}
	return os.WriteFile(filepath.Join(to, migratedMarker), []byte("copied from "+from+"\n"), 0o600)
}

// copyEntry copies a file, folder or symbolic link, keeping permissions
// (users.toml and sessions.json are 0600).
func copyEntry(from, to string) error {
	info, err := os.Lstat(from)
	if err != nil {
		return err
	}
	switch {
	case info.Mode()&fs.ModeSymlink != 0:
		link, err := os.Readlink(from)
		if err != nil {
			return err
		}
		return os.Symlink(link, to)
	case info.IsDir():
		if err := os.Mkdir(to, info.Mode().Perm()); err != nil {
			return err
		}
		entries, err := os.ReadDir(from)
		if err != nil {
			return err
		}
		for _, entry := range entries {
			if err := copyEntry(filepath.Join(from, entry.Name()), filepath.Join(to, entry.Name())); err != nil {
				return err
			}
		}
		return nil
	case !info.Mode().IsRegular():
		return nil // sockets and the like aren't settings
	}
	source, err := os.Open(from)
	if err != nil {
		return err
	}
	defer source.Close()
	target, err := os.OpenFile(to, os.O_WRONLY|os.O_CREATE|os.O_EXCL, info.Mode().Perm())
	if err != nil {
		return err
	}
	if _, err := io.Copy(target, source); err != nil {
		target.Close()
		return err
	}
	return target.Close()
}
