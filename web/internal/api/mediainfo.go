package api

import (
	"errors"
	"net/http"
	"os"
	"path/filepath"
	"strconv"
	"syscall"

	"blackbird/web/internal/fsops"
	"blackbird/web/internal/httpx"
	"blackbird/web/internal/mediainfo"
)

func (s *Server) fileMediaInfo(w http.ResponseWriter, r *http.Request) {
	index, err := strconv.Atoi(r.PathValue("index"))
	if err != nil || index < 0 {
		httpx.Error(w, 400, "the file index must be a number")
		return
	}
	select {
	case s.mediaSlots <- struct{}{}:
		defer func() { <-s.mediaSlots }()
	default:
		w.Header().Set("Retry-After", "2")
		httpx.Error(w, 429, "the server is inspecting other files; try again shortly")
		return
	}
	_, files, ok := s.dataRequest(w, r)
	if !ok {
		return
	}
	if index >= len(files) {
		httpx.Error(w, 404, "this file is not in the torrent")
		return
	}
	f := files[index]
	if !f.complete {
		httpx.Error(w, 409, "the file must finish downloading before it can be inspected")
		return
	}
	file, err := s.openMediaFile(f)
	if errors.Is(err, fsops.ErrOutsideRoots) {
		httpx.Error(w, 403, "%v", err)
		return
	}
	if err != nil {
		httpx.Error(w, 404, "the completed file isn't readable on the Blackbird server")
		return
	}
	defer file.Close()
	report, err := mediainfo.Inspect(r.Context(), file, filepath.Base(f.rel), f.size)
	if err != nil {
		status := http.StatusUnprocessableEntity
		if errors.Is(err, mediainfo.ErrUnavailable) {
			status = http.StatusServiceUnavailable
		} else if errors.Is(err, mediainfo.ErrTimeout) {
			status = http.StatusGatewayTimeout
		}
		httpx.Error(w, status, "%v", err)
		return
	}
	httpx.WriteJSON(w, 200, report)
}

// Keep the open confined to the root even if a directory or symlink changes
// after Resolve. Non-blocking opens let us reject FIFOs without waiting.
func (s *Server) openMediaFile(f dataFile) (*os.File, error) {
	resolved, root, err := s.roots.Resolve(f.full)
	if err != nil {
		return nil, err
	}
	rel, err := filepath.Rel(root, resolved)
	if err != nil || !filepath.IsLocal(rel) {
		return nil, fsops.ErrOutsideRoots
	}
	storage, err := os.OpenRoot(root)
	if err != nil {
		return nil, err
	}
	defer storage.Close()
	file, err := storage.OpenFile(rel, os.O_RDONLY|syscall.O_NONBLOCK, 0)
	if err != nil {
		return nil, err
	}
	info, err := file.Stat()
	if err != nil || !info.Mode().IsRegular() || info.Size() != f.size {
		file.Close()
		return nil, errors.New("the torrent file isn't a regular file of the expected size")
	}
	return file, nil
}
