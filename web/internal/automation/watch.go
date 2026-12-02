package automation

import (
	"context"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"os"
	"path/filepath"
	"strings"
	"time"

	"blackbird/web/internal/engine"
	"blackbird/web/internal/torrentfile"
)

// Watched folders (plan E31.4): the server looks in each folder on every
// evaluation (10 s), adds .torrent and .magnet files through the normal add
// path, then moves them to a .added subfolder or deletes them. There is no
// platform file-watching dependency: a directory listing every 10 seconds
// is cheap and works on network shares.

// WatchRule is the rule's name.
const WatchRule = "watch"

// WatchFolder is one watched folder and what its torrents get.
type WatchFolder struct {
	Path        string   `json:"path"`
	Label       string   `json:"label,omitempty"`
	Destination string   `json:"destination,omitempty"`
	Tags        []string `json:"tags,omitempty"`
	Start       bool     `json:"start"`
	// Delete removes a file once added, instead of moving it to .added.
	Delete bool `json:"delete,omitempty"`
}

// AddedFolder is where added files go.
const AddedFolder = ".added"

// WatchFile is one file ready to add.
type WatchFile struct {
	Folder WatchFolder
	Name   string // file name, for messages
	Hash   string
	// Exactly one of Torrent and Magnet is set.
	Torrent []byte
	Magnet  string
}

// Watch is the rule.
type Watch struct {
	Folders func() []WatchFolder
	// Inside reports whether a path lies inside the download roots.
	Inside func(path string) bool
	// Add adds one file through the normal add path; an error is retried.
	Add func(ctx context.Context, file WatchFile) error
}

func (Watch) Name() string { return WatchRule }

const (
	// settle skips files changed this recently: they may still be written.
	settle = 2 * time.Second
	// maxWatchFile matches the add path's limit for .torrent files.
	maxWatchFile = 10 << 20
)

func (w Watch) Evaluate(_ context.Context, in Input) ([]Action, error) {
	known := make(map[string]bool, len(in.Snapshot.Rows))
	for _, row := range in.Snapshot.Rows {
		known[row.Hash] = true
	}
	var actions []Action
	for _, folder := range w.Folders() {
		entries, err := os.ReadDir(folder.Path)
		if err != nil {
			actions = append(actions, Action{
				Key: "folder:" + folder.Path + ":" + describe(err), Effect: noEffect, Level: engine.Warn,
				Reason: fmt.Sprintf("The watched folder %s can't be read: %s.", folder.Path, describe(err)),
			})
			continue
		}
		for _, entry := range entries {
			name := entry.Name()
			kind := strings.ToLower(filepath.Ext(name))
			if strings.HasPrefix(name, ".") || entry.IsDir() || kind != ".torrent" && kind != ".magnet" {
				continue
			}
			if action, ok := w.consider(folder, name, kind, known, in.Now); ok {
				actions = append(actions, action)
			}
		}
	}
	return actions, nil
}

// consider looks at one file; ok is false when there is nothing to do yet.
func (w Watch) consider(folder WatchFolder, name, kind string, known map[string]bool, now time.Time) (Action, bool) {
	path := filepath.Join(folder.Path, name)
	info, err := os.Lstat(path)
	if err != nil {
		return Action{}, false // gone since the listing
	}
	if now.Sub(info.ModTime()) < settle {
		return Action{}, false
	}
	// The same file again (changed or replaced) is a new key.
	id := fmt.Sprintf("%s:%d:%d", path, info.Size(), info.ModTime().UnixNano())
	skip := func(why string) (Action, bool) {
		return Action{
			Key: "skip:" + id, Effect: noEffect, Level: engine.Warn,
			Reason: fmt.Sprintf("Skipped %s in the watched folder %s: %s.", name, folder.Path, why),
		}, true
	}
	source := path
	if info.Mode()&fs.ModeSymlink != 0 {
		target, err := filepath.EvalSymlinks(path)
		if err != nil {
			return skip("it is a link to something that doesn't exist")
		}
		if w.Inside == nil || !w.Inside(target) {
			return skip("it is a link that leads outside the download roots")
		}
		source = target
	} else if !info.Mode().IsRegular() {
		return skip("it isn't a regular file")
	}
	data, err := readLimited(source)
	switch {
	case errors.Is(err, errTooLarge):
		return skip(fmt.Sprintf("it is larger than %d MiB", maxWatchFile>>20))
	case err != nil:
		return skip("it can't be read (" + describe(err) + ")")
	}
	file := WatchFile{Folder: folder, Name: name}
	if kind == ".torrent" {
		torrent, err := torrentfile.Parse(data)
		if err != nil {
			return skip("it isn't a valid .torrent file (" + err.Error() + ")")
		}
		file.Torrent, file.Hash = data, torrent.Hash
	} else {
		line := firstLine(string(data))
		magnet, err := torrentfile.ParseMagnet(line)
		if err != nil {
			return skip("it doesn't hold a magnet link (" + err.Error() + ")")
		}
		file.Magnet, file.Hash = line, magnet.Hash
	}
	if known[file.Hash] {
		return Action{
			Key: "dup:" + id, Level: engine.Warn,
			Effect: func(context.Context) error { return finish(folder, name) },
			Reason: fmt.Sprintf("%s in the watched folder %s is already in rtorrent; %s.", name, folder.Path, afterward(folder)),
		}, true
	}
	return Action{
		Key: "add:" + id,
		Effect: func(ctx context.Context) error {
			if err := w.Add(ctx, file); err != nil {
				return err
			}
			return finish(folder, name)
		},
		Reason: fmt.Sprintf("Added %s from the watched folder %s; %s.", name, folder.Path, afterward(folder)),
	}, true
}

func afterward(folder WatchFolder) string {
	if folder.Delete {
		return "the file was deleted"
	}
	return "the file was moved to " + AddedFolder
}

// finish moves an added file to .added (keeping both if the name is taken)
// or deletes it. A link is moved or deleted itself, never its target.
func finish(folder WatchFolder, name string) error {
	path := filepath.Join(folder.Path, name)
	if folder.Delete {
		if err := os.Remove(path); err != nil && !errors.Is(err, fs.ErrNotExist) {
			return err
		}
		return nil
	}
	dir := filepath.Join(folder.Path, AddedFolder)
	if err := os.MkdirAll(dir, 0o755); err != nil {
		return err
	}
	dest := filepath.Join(dir, name)
	ext := filepath.Ext(name)
	for n := 2; exists(dest); n++ {
		dest = filepath.Join(dir, fmt.Sprintf("%s (%d)%s", strings.TrimSuffix(name, ext), n, ext))
	}
	if err := os.Rename(path, dest); err != nil && !errors.Is(err, fs.ErrNotExist) {
		return err
	}
	return nil
}

func exists(path string) bool {
	_, err := os.Lstat(path)
	return err == nil
}

var errTooLarge = errors.New("too large")

func readLimited(path string) ([]byte, error) {
	file, err := os.Open(path)
	if err != nil {
		return nil, err
	}
	defer file.Close()
	data, err := io.ReadAll(io.LimitReader(file, maxWatchFile+1))
	if err != nil {
		return nil, err
	}
	if len(data) > maxWatchFile {
		return nil, errTooLarge
	}
	return data, nil
}

func describe(err error) string {
	switch {
	case errors.Is(err, fs.ErrPermission):
		return "permission denied"
	case errors.Unwrap(err) != nil:
		return errors.Unwrap(err).Error()
	}
	return err.Error()
}

func firstLine(text string) string {
	for _, line := range strings.Split(text, "\n") {
		if line = strings.TrimSpace(line); line != "" {
			return line
		}
	}
	return ""
}
