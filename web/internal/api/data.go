package api

import (
	"archive/zip"
	"context"
	"errors"
	"fmt"
	"io"
	"mime"
	"net/http"
	"net/url"
	"os"
	"path"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"time"

	"rstorrent/web/internal/auth"
	"rstorrent/web/internal/engine"
	"rstorrent/web/internal/fsops"
	"rstorrent/web/internal/httpx"
	"rstorrent/web/internal/rpc"
)

// Downloading torrent data from the browser (E32.1). Paths come from
// rtorrent's file list and the torrent's folder, never from the request,
// and must resolve inside the download roots.

// dataFile is one of a torrent's files.
type dataFile struct {
	rel      string // path inside the torrent, with "/" separators
	full     string // where rtorrent keeps it
	size     int64
	complete bool
	skipped  bool // priority Skip: not wanted
}

func (s *Server) dataFiles(ctx context.Context, t engine.Torrent) ([]dataFile, error) {
	request, err := rpc.FileMulticall(t.Hash, rpc.FilePath, rpc.FileSizeBytes, rpc.FileCompletedChunks, rpc.FileSizeChunks, rpc.FilePriority)
	if err != nil {
		return nil, err
	}
	rows, err := s.rows(ctx, request)
	if err != nil {
		return nil, err
	}
	base := dataPath(t)
	multi := t.Flags.Has(engine.MultiFile)
	files := make([]dataFile, 0, len(rows))
	for _, row := range rows {
		rel, _ := row[0].String()
		size, _ := row[1].Int()
		done, _ := row[2].Int()
		chunks, _ := row[3].Int()
		priority, _ := row[4].Int()
		full, err := filePathIn(base, rel, multi)
		if err != nil {
			return nil, err
		}
		f := dataFile{rel: filepath.ToSlash(rel), full: full, size: size, complete: done >= chunks, skipped: priority == 0}
		if !multi {
			f.rel = t.Name
		}
		files = append(files, f)
	}
	return files, nil
}

// filePathIn is where a torrent file lives: its folder plus the path
// rtorrent lists, which must stay inside the folder whatever the .torrent
// claims. A single-file torrent's data path is the file itself.
func filePathIn(base, rel string, multi bool) (string, error) {
	if !multi {
		return base, nil
	}
	if !filepath.IsLocal(rel) {
		return "", fmt.Errorf("the torrent lists a file outside its folder: %q", rel)
	}
	return filepath.Join(base, rel), nil
}

// downloadLimits bound each user's downloads: streams at once and starts a minute.
const (
	maxDownloadStreams  = 4
	maxDownloadsAMinute = 60
)

type downloadLimiter struct {
	mu     sync.Mutex
	active map[string]int
	starts map[string][]time.Time
}

// acquire takes a slot for user, or says how long to wait.
func (l *downloadLimiter) acquire(user string, now time.Time) (release func(), wait time.Duration) {
	l.mu.Lock()
	defer l.mu.Unlock()
	if l.active == nil {
		l.active, l.starts = map[string]int{}, map[string][]time.Time{}
	}
	recent := l.starts[user][:0]
	for _, at := range l.starts[user] {
		if now.Sub(at) < time.Minute {
			recent = append(recent, at)
		}
	}
	l.starts[user] = recent
	switch {
	case l.active[user] >= maxDownloadStreams:
		return nil, 5 * time.Second
	case len(recent) >= maxDownloadsAMinute:
		return nil, time.Minute - now.Sub(recent[0])
	}
	l.active[user]++
	l.starts[user] = append(recent, now)
	var once sync.Once
	return func() {
		once.Do(func() {
			l.mu.Lock()
			l.active[user]--
			l.mu.Unlock()
		})
	}, 0
}

// dataRequest checks what every data download needs.
func (s *Server) dataRequest(w http.ResponseWriter, r *http.Request) (engine.Torrent, []dataFile, bool) {
	torrent, ok := s.detailTorrent(w, r)
	if !ok {
		return torrent, nil, false
	}
	if s.roots.Empty() {
		httpx.Error(w, http.StatusConflict, "%v", fsops.ErrNoRoots)
		return torrent, nil, false
	}
	files, err := s.dataFiles(r.Context(), torrent)
	if err != nil {
		s.daemonError(w, err)
		return torrent, nil, false
	}
	return torrent, files, true
}

// startDownload ends a ?check=1 request (every check passed: 204) or takes
// one of the user's download slots; false when the response is written.
func (s *Server) startDownload(w http.ResponseWriter, r *http.Request) (func(), bool) {
	if r.URL.Query().Get("check") == "1" {
		w.Header().Set("Cache-Control", "no-store")
		w.WriteHeader(http.StatusNoContent)
		return nil, false
	}
	principal, _ := auth.PrincipalFrom(r.Context())
	release, wait := s.downloads.acquire(principal.Name, time.Now())
	if release == nil {
		w.Header().Set("Retry-After", strconv.Itoa(max(1, int(wait.Seconds()+0.5))))
		httpx.Error(w, http.StatusTooManyRequests, "too many downloads at once; try again shortly")
		return nil, false
	}
	return release, true
}

// openData resolves a file inside the roots and opens it.
func (s *Server) openData(f dataFile) (*os.File, os.FileInfo, error) {
	resolved, _, err := s.roots.Resolve(f.full)
	if err != nil {
		return nil, nil, err
	}
	file, err := os.Open(resolved)
	if err != nil {
		return nil, nil, err
	}
	info, err := file.Stat()
	if err != nil || !info.Mode().IsRegular() {
		file.Close()
		return nil, nil, fmt.Errorf("%s isn't a regular file", f.rel)
	}
	return file, info, nil
}

// noStore keeps proxies and browsers from keeping a copy.
func noStore(w http.ResponseWriter, filename string) {
	h := w.Header()
	h.Set("Cache-Control", "no-store, private")
	h.Set("Content-Disposition", "attachment; filename*=UTF-8''"+url.PathEscape(filename))
	h.Set("X-Content-Type-Options", "nosniff")
}

// fileData serves one file, with range requests.
func (s *Server) fileData(w http.ResponseWriter, r *http.Request) {
	index, err := strconv.Atoi(r.PathValue("index"))
	if err != nil || index < 0 {
		httpx.Error(w, http.StatusBadRequest, "the file index must be a number")
		return
	}
	torrent, files, ok := s.dataRequest(w, r)
	if !ok {
		return
	}
	if index >= len(files) {
		httpx.Error(w, http.StatusNotFound, "the torrent has %d files", len(files))
		return
	}
	f := files[index]
	if !f.complete {
		httpx.Error(w, http.StatusConflict, "%s isn't fully downloaded yet", f.rel)
		return
	}
	file, info, err := s.openData(f)
	if errors.Is(err, fsops.ErrOutsideRoots) {
		httpx.Error(w, http.StatusForbidden, "%v", err)
		return
	}
	if err != nil {
		httpx.Error(w, http.StatusNotFound, "can't read %s: %v", f.rel, err)
		return
	}
	defer file.Close()
	release, ok := s.startDownload(w, r)
	if !ok {
		return
	}
	defer release()
	name := path.Base(f.rel)
	s.audit(r, "download", []string{torrent.Hash}, "file", f.rel, "bytes", info.Size(), "range", r.Header.Get("Range") != "")
	noStore(w, name)
	contentType := mime.TypeByExtension(filepath.Ext(name))
	if contentType == "" {
		contentType = "application/octet-stream"
	}
	w.Header().Set("Content-Type", contentType)
	http.ServeContent(w, r, name, info.ModTime(), file)
}

// zipData streams a folder of the torrent, or all of it, as an uncompressed
// zip. Nothing is buffered: each file is copied straight into the response.
func (s *Server) zipData(w http.ResponseWriter, r *http.Request) {
	folder := strings.Trim(r.URL.Query().Get("folder"), "/")
	if folder != "" && (!filepath.IsLocal(folder) || strings.Contains(folder, "\\")) {
		httpx.Error(w, http.StatusBadRequest, "folder must be a path inside the torrent")
		return
	}
	torrent, files, ok := s.dataRequest(w, r)
	if !ok {
		return
	}
	var chosen []dataFile
	incomplete := 0
	for _, f := range files {
		if folder != "" && f.rel != folder && !strings.HasPrefix(f.rel, folder+"/") {
			continue
		}
		switch {
		case f.skipped:
		case !f.complete:
			incomplete++
		default:
			chosen = append(chosen, f)
		}
	}
	switch {
	case incomplete > 0:
		httpx.Error(w, http.StatusConflict, "%d files aren't fully downloaded yet", incomplete)
		return
	case len(chosen) == 0:
		httpx.Error(w, http.StatusNotFound, "no downloaded files there")
		return
	}
	// Check every file before the first byte goes out.
	for _, f := range chosen {
		if _, _, err := s.roots.Resolve(f.full); err != nil {
			httpx.Error(w, http.StatusForbidden, "%s: %v", f.rel, err)
			return
		}
	}
	release, ok := s.startDownload(w, r)
	if !ok {
		return
	}
	defer release()
	// Entries keep the folder's own name: Name/… for the whole torrent.
	top := torrent.Name
	trim := ""
	if folder != "" {
		top, trim = path.Base(folder), folder+"/"
	}
	var total int64
	for _, f := range chosen {
		total += f.size
	}
	s.audit(r, "download", []string{torrent.Hash}, "folder", folder, "files", len(chosen), "bytes", total)
	noStore(w, top+".zip")
	w.Header().Set("Content-Type", "application/zip")
	zw := zip.NewWriter(w)
	for _, f := range chosen {
		name := top
		if torrent.Flags.Has(engine.MultiFile) && f.rel != folder {
			name = top + "/" + strings.TrimPrefix(f.rel, trim)
		}
		if err := s.zipOne(zw, f, name); err != nil {
			// Halfway through, the only honest answer is a broken download.
			s.log.Warn("zip download stopped", "hash", torrent.Hash, "file", f.rel, "error", err)
			panic(http.ErrAbortHandler)
		}
	}
	if err := zw.Close(); err != nil {
		panic(http.ErrAbortHandler)
	}
}

func (s *Server) zipOne(zw *zip.Writer, f dataFile, name string) error {
	file, info, err := s.openData(f)
	if err != nil {
		return err
	}
	defer file.Close()
	header := &zip.FileHeader{Name: name, Method: zip.Store, Modified: info.ModTime()}
	header.SetMode(info.Mode())
	entry, err := zw.CreateHeader(header)
	if err != nil {
		return err
	}
	_, err = io.Copy(entry, file)
	return err
}
