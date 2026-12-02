// Package meta reads what rtorrent doesn't report over RPC about a torrent
// (its comment, creator and creation date) from the copy of the .torrent
// that rtorrent keeps in its session folder (W-S6: <session.path><HASH>.torrent).
// The live hub must never wait on disk or RPC, so Peek only returns what is
// cached and loads the rest in the background; REST handlers use Load.
package meta

import (
	"context"
	"errors"
	"io"
	"log/slog"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"time"

	"blackbird/web/internal/torrentfile"
)

// maxTorrentBytes matches the add path's limit for .torrent files.
const maxTorrentBytes = 10 << 20

// maxCached bounds the cache; past it the cache starts over.
const maxCached = 8192

// Info is the .torrent's descriptive metadata. Found is false when the file
// couldn't be read, so the fields are unknown rather than empty.
type Info struct {
	Found        bool
	Comment      string
	CreatedBy    string
	CreationDate int64
}

// Reader finds session files and caches what it read.
type Reader struct {
	// dir is the configured session folder; empty means ask rtorrent.
	dir         string
	sessionPath func(ctx context.Context) (string, error)
	log         *slog.Logger

	mu       sync.Mutex
	resolved string
	cache    map[string]Info
	// missed holds when a file wasn't found, so it is tried again later
	// (rtorrent may write the session copy just after the torrent appears).
	missed  map[string]time.Time
	loading map[string]bool
	now     func() time.Time
}

// retryMissing is how long a missing session file stays unknown before
// the reader looks again.
const retryMissing = time.Minute

// New makes a reader. dir is config's session_dir (may be empty);
// sessionPath asks rtorrent for session.path when dir is empty.
func New(dir string, sessionPath func(ctx context.Context) (string, error), log *slog.Logger) *Reader {
	if log == nil {
		log = slog.New(slog.DiscardHandler)
	}
	return &Reader{dir: dir, sessionPath: sessionPath, log: log, cache: map[string]Info{}, missed: map[string]time.Time{}, loading: map[string]bool{}, now: time.Now}
}

func validHash(hash string) bool {
	if len(hash) != 40 {
		return false
	}
	for _, r := range hash {
		if !(r >= '0' && r <= '9' || r >= 'A' && r <= 'F') {
			return false
		}
	}
	return true
}

// Peek returns cached metadata without blocking. On a miss it starts one
// background load, so a later call (the next poll's frame) has it.
func (r *Reader) Peek(hash string) Info {
	hash = strings.ToUpper(hash)
	if r == nil || !validHash(hash) {
		return Info{}
	}
	r.mu.Lock()
	info, ok := r.cache[hash]
	missedAt, missed := r.missed[hash]
	if ok || r.loading[hash] || missed && r.now().Sub(missedAt) < retryMissing {
		r.mu.Unlock()
		return info
	}
	r.loading[hash] = true
	r.mu.Unlock()
	go func() {
		r.Load(context.Background(), hash)
		r.mu.Lock()
		delete(r.loading, hash)
		r.mu.Unlock()
	}()
	return Info{}
}

// Load returns the metadata, reading the session file if it isn't cached.
// A file that can't be read stays unknown for a minute, then is tried again.
func (r *Reader) Load(ctx context.Context, hash string) Info {
	hash = strings.ToUpper(hash)
	if r == nil || !validHash(hash) {
		return Info{}
	}
	r.mu.Lock()
	if info, ok := r.cache[hash]; ok {
		r.mu.Unlock()
		return info
	}
	if at, missed := r.missed[hash]; missed && r.now().Sub(at) < retryMissing {
		r.mu.Unlock()
		return Info{}
	}
	r.mu.Unlock()

	dir, err := r.folder(ctx)
	if err != nil {
		// Not cached: the daemon may come back with an answer.
		r.log.Debug("session folder unknown", "error", err)
		return Info{}
	}
	info := read(filepath.Join(dir, hash+".torrent"))
	r.mu.Lock()
	defer r.mu.Unlock()
	if !info.Found {
		if len(r.missed) >= maxCached {
			r.missed = map[string]time.Time{}
		}
		r.missed[hash] = r.now()
		return info
	}
	delete(r.missed, hash)
	if len(r.cache) >= maxCached {
		r.cache = map[string]Info{}
	}
	r.cache[hash] = info
	return info
}

func (r *Reader) folder(ctx context.Context) (string, error) {
	if r.dir != "" {
		return r.dir, nil
	}
	r.mu.Lock()
	resolved := r.resolved
	r.mu.Unlock()
	if resolved != "" {
		return resolved, nil
	}
	if r.sessionPath == nil {
		return "", errors.New("no session folder configured")
	}
	path, err := r.sessionPath(ctx)
	if err != nil {
		return "", err
	}
	if path == "" || !filepath.IsAbs(path) {
		return "", errors.New("rtorrent has no session folder")
	}
	r.mu.Lock()
	r.resolved = path
	r.mu.Unlock()
	return path, nil
}

func read(path string) Info {
	file, err := os.Open(path)
	if err != nil {
		return Info{}
	}
	defer file.Close()
	data, err := io.ReadAll(io.LimitReader(file, maxTorrentBytes+1))
	if err != nil || len(data) > maxTorrentBytes {
		return Info{}
	}
	t, err := torrentfile.Parse(data)
	if err != nil {
		return Info{}
	}
	return Info{Found: true, Comment: t.Comment, CreatedBy: t.CreatedBy, CreationDate: t.CreationDate}
}
