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
	"blackbird/web/internal/fsops"
	"blackbird/web/internal/torrentfile"
	"blackbird/web/protocol"
	"golang.org/x/sys/unix"
)

// Watched folders (plan E31.4): the server looks in each folder on every
// evaluation (10 s), adds .torrent and .magnet files through the normal add
// path, then moves them to a .added subfolder or deletes them. There is no
// platform file-watching dependency: a directory listing every 10 seconds
// is cheap and works on network shares.

// WatchRule is the rule's name.
const WatchRule = "watch"

// WatchFolder is one watched folder and what its torrents get.
type WatchFolder = protocol.WatchFolder

// AddedFolder is where added files go.
const AddedFolder = ".added"

// WatchFile is one file ready to add.
type WatchFile struct {
	Folder WatchFolder
	Route  protocol.WatchRoute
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
	Add     func(ctx context.Context, file WatchFile) error
	Report  func(protocol.WatchImport)
	Resolve func(context.Context, WatchFolder, string) (protocol.WatchRoute, error)
}

func (Watch) Name() string { return WatchRule }

const (
	// settle skips files changed this recently: they may still be written.
	settle = 2 * time.Second
	// maxWatchFile matches the add path's limit for .torrent files.
	maxWatchFile = 10 << 20
)

// Route applies the same relative-directory rules for preview and import.
func Route(folder WatchFolder, name string) (protocol.WatchRoute, error) {
	rel := filepath.Clean(name)
	ext := strings.ToLower(filepath.Ext(rel))
	if name != rel || !filepath.IsLocal(rel) || strings.ContainsAny(rel, "\x00\r\n") || (ext != ".torrent" && ext != ".magnet") {
		return protocol.WatchRoute{}, errors.New("enter a relative .torrent or .magnet path")
	}
	for part := range strings.SplitSeq(rel, string(filepath.Separator)) {
		if strings.HasPrefix(part, ".") {
			return protocol.WatchRoute{}, errors.New("hidden files and folders are not watched")
		}
	}
	dir := filepath.Dir(rel)
	if dir != "." && !folder.Recursive {
		return protocol.WatchRoute{}, errors.New("enable recursive watching for subfolders")
	}
	result := protocol.WatchRoute{Destination: folder.Destination, CompletedDestination: folder.CompletedDestination, Label: folder.Label}
	if dir != "." {
		if folder.LabelFromPath && result.Label == "" {
			result.Label = filepath.ToSlash(dir)
		}
		if folder.MirrorPath {
			if result.Destination != "" {
				result.Destination = filepath.Join(result.Destination, dir)
			}
			if result.CompletedDestination != "" {
				result.CompletedDestination = filepath.Join(result.CompletedDestination, dir)
			}
		}
	}
	return result, nil
}

func (w Watch) Evaluate(ctx context.Context, in Input) ([]Action, error) {
	known := make(map[string]bool, len(in.Snapshot.Rows))
	for _, row := range in.Snapshot.Rows {
		known[row.Hash] = true
	}
	folders := w.Folders()
	roots := make(map[string]bool, len(folders))
	for _, folder := range folders {
		roots[folder.Path] = true
	}
	var actions []Action
	for _, folder := range folders {
		failure := func(path string, err error) {
			name, _ := filepath.Rel(folder.Path, path)
			message := fmt.Sprintf("The watched folder %s can't be read: %s.", path, describe(err))
			actions = append(actions, Action{Key: "folder:" + path + ":" + describe(err), Level: engine.Warn, Reason: message,
				Effect: func(context.Context) error {
					w.report(in.Now, WatchFile{Folder: folder, Name: name}, "failed", message)
					return nil
				}})
		}
		if w.Inside != nil && !w.Inside(folder.Path) {
			failure(folder.Path, errors.New("outside the download roots"))
			continue
		}
		_ = filepath.WalkDir(folder.Path, func(path string, entry fs.DirEntry, err error) error {
			if err != nil {
				failure(path, err)
				return nil
			}
			if path == folder.Path {
				if !entry.IsDir() {
					failure(path, errors.New("not a directory"))
				}
				return nil
			}
			if strings.HasPrefix(entry.Name(), ".") || roots[path] || entry.IsDir() && !folder.Recursive {
				if entry.IsDir() {
					return filepath.SkipDir
				}
				return nil
			}
			if entry.IsDir() {
				return nil
			}
			kind := strings.ToLower(filepath.Ext(entry.Name()))
			if kind != ".torrent" && kind != ".magnet" {
				return nil
			}
			name, err := filepath.Rel(folder.Path, path)
			if err == nil {
				if action, ok := w.consider(ctx, folder, name, kind, known, in.Now); ok {
					actions = append(actions, action)
				}
			}
			return nil
		})
	}
	return actions, nil
}

func (w Watch) report(at time.Time, file WatchFile, status, message string) {
	if w.Report != nil {
		w.Report(protocol.WatchImport{At: at, Folder: file.Folder.Path, File: file.Name,
			Hash: file.Hash, Status: status, Message: message, WatchRoute: file.Route})
	}
}

var ErrWatchDuplicate = errors.New("already in rtorrent")

// consider looks at one file; ok is false when there is nothing to do yet.
func (w Watch) consider(ctx context.Context, folder WatchFolder, name, kind string, known map[string]bool, now time.Time) (Action, bool) {
	path := filepath.Join(folder.Path, name)
	info, err := os.Lstat(path)
	if err != nil {
		return Action{}, false // gone since the listing
	}
	id := fmt.Sprintf("%s:%d:%d", path, info.Size(), info.ModTime().UnixNano())
	file := WatchFile{Folder: folder, Name: name}
	skip := func(why string) (Action, bool) {
		message := fmt.Sprintf("Skipped %s in the watched folder %s: %s.", name, folder.Path, why)
		return Action{Key: "skip:" + why + ":" + id, Level: engine.Warn, Reason: message,
			Effect: func(context.Context) error { w.report(now, file, "skipped", message); return nil }}, true
	}
	unsettled := func() (Action, bool) {
		if w.Report != nil {
			return skip("waiting for the file to finish being written")
		}
		return Action{}, false
	}
	if now.Sub(info.ModTime()) < settle {
		return unsettled()
	}
	var errRoute error
	if w.Resolve != nil {
		file.Route, errRoute = w.Resolve(ctx, folder, name)
	} else {
		file.Route, errRoute = Route(folder, name)
	}
	if errRoute != nil {
		message := errRoute.Error()
		return Action{Key: "route:" + id, Level: engine.Warn, Reason: message,
			Effect: func(context.Context) error { w.report(now, file, "failed", message); return errRoute }}, true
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
	if target, err := os.Stat(source); err != nil || !target.Mode().IsRegular() {
		return skip("it doesn't point to a regular file")
	} else if now.Sub(target.ModTime()) < settle {
		return unsettled()
	}
	data, err := readLimited(source)
	switch {
	case errors.Is(err, errTooLarge):
		return skip(fmt.Sprintf("it is larger than %d MiB", maxWatchFile>>20))
	case err != nil:
		return skip("it can't be read (" + describe(err) + ")")
	}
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
	duplicate := known[file.Hash]
	message := fmt.Sprintf("Added %s from the watched folder %s; %s.", name, folder.Path, afterward(folder))
	key, level := "add:", engine.Info
	if duplicate {
		key, level = "dup:", engine.Warn
		message = fmt.Sprintf("%s in the watched folder %s is already in rtorrent; %s.", name, folder.Path, afterward(folder))
	}
	return Action{Key: key + id, Level: level, Reason: message,
		Effect: func(ctx context.Context) error {
			if err := sameDrop(path, info); err != nil {
				w.report(now, file, "failed", err.Error())
				return err
			}
			status, detail := "added", message
			if duplicate || known[file.Hash] {
				status, detail = "duplicate", "The torrent is already in rtorrent."
			} else if err := w.Add(ctx, file); errors.Is(err, ErrWatchDuplicate) {
				status, detail = "duplicate", "The torrent is already in rtorrent."
			} else if err != nil {
				w.report(now, file, "failed", err.Error())
				return err
			}
			known[file.Hash] = true
			if err := finish(folder, name, info); err != nil {
				w.report(now, file, "failed", "Torrent is in rtorrent, but the source was kept: "+err.Error())
				return err
			}
			w.report(now, file, status, detail)
			return nil
		}}, true
}

func sameDrop(path string, before fs.FileInfo) error {
	after, err := os.Lstat(path)
	if err != nil {
		return err
	}
	if !os.SameFile(before, after) || before.Size() != after.Size() || !before.ModTime().Equal(after.ModTime()) {
		return errors.New("the dropped file changed during import")
	}
	return nil
}

func afterward(folder WatchFolder) string {
	if folder.Delete {
		return "the file was deleted"
	}
	return "the file was moved to " + AddedFolder
}

// finish moves an added file to .added (keeping both if the name is taken)
// or deletes it. A link is moved or deleted itself, never its target.
func finish(folder WatchFolder, name string, before fs.FileInfo) error {
	path := filepath.Join(folder.Path, name)
	if err := sameDrop(path, before); err != nil {
		return err
	}
	if folder.Delete {
		return os.Remove(path)
	}
	dir := folder.Path
	parts := strings.Split(filepath.Join(AddedFolder, filepath.Dir(name)), string(filepath.Separator))
	for _, part := range parts {
		dir = filepath.Join(dir, part)
		if err := os.Mkdir(dir, 0o755); err != nil && !errors.Is(err, fs.ErrExist) {
			return err
		}
		info, err := os.Lstat(dir)
		if err != nil {
			return err
		}
		if !info.IsDir() {
			return fmt.Errorf("%s must be a real directory", dir)
		}
	}
	base := filepath.Base(name)
	ext := filepath.Ext(base)
	for n := 1; ; n++ {
		target := base
		if n > 1 {
			target = fmt.Sprintf("%s (%d)%s", strings.TrimSuffix(base, ext), n, ext)
		}
		if err := fsops.RenameNoReplace(path, filepath.Join(dir, target)); errors.Is(err, fs.ErrExist) {
			continue
		} else if err != nil {
			return err
		}
		return nil
	}
}

var errTooLarge = errors.New("too large")

func readLimited(path string) ([]byte, error) {
	file, err := os.OpenFile(path, os.O_RDONLY|unix.O_NOFOLLOW|unix.O_NONBLOCK, 0)
	if err != nil {
		return nil, err
	}
	defer file.Close()
	if opened, err := file.Stat(); err != nil || !opened.Mode().IsRegular() {
		return nil, errors.New("not a regular file")
	}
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
