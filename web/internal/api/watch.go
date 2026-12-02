package api

import (
	"context"
	"errors"
	"fmt"
	"net/http"
	"os"
	"path/filepath"
	"slices"
	"strings"

	"blackbird/web/internal/automation"
	"blackbird/web/internal/engine"
	"blackbird/web/internal/httpx"
	"blackbird/web/protocol"
)

// Watched folders (E31.4): kept in the state file; the automation runner's
// watch rule looks in them every 10 seconds and adds what it finds here.

const maxWatchFolders = 50

func (st *stateStore) watchFolders() []automation.WatchFolder {
	st.mu.Lock()
	defer st.mu.Unlock()
	return slices.Clone(st.data.WatchFolders)
}

func (st *stateStore) setWatchFolders(folders []automation.WatchFolder) error {
	st.mu.Lock()
	defer st.mu.Unlock()
	st.data.WatchFolders = folders
	return st.saveLocked()
}

// insideRoots reports whether path lies inside a download root.
func (s *Server) insideRoots(path string) bool {
	_, _, err := s.roots.Resolve(path)
	return err == nil
}

func (s *Server) getWatchFolders(w http.ResponseWriter, _ *http.Request) {
	out := protocol.WatchFolders{Folders: []protocol.WatchFolder{}}
	for _, f := range s.state.watchFolders() {
		out.Folders = append(out.Folders, protocol.WatchFolder(f))
	}
	httpx.WriteJSON(w, http.StatusOK, out)
}

func (s *Server) putWatchFolders(w http.ResponseWriter, r *http.Request) {
	var request protocol.WatchFolders
	if !httpx.DecodeJSON(w, r, &request) {
		return
	}
	folders, err := s.validWatchFolders(request.Folders)
	if err != nil {
		httpx.Error(w, http.StatusBadRequest, "%v", err)
		return
	}
	for _, f := range folders {
		if err := os.MkdirAll(f.Path, 0o755); err != nil {
			httpx.Error(w, http.StatusBadRequest, "can't create %s: %v", f.Path, err)
			return
		}
	}
	if err := s.state.setWatchFolders(folders); err != nil {
		httpx.Error(w, http.StatusInternalServerError, "%v", err)
		return
	}
	s.audit(r, "watch-folders", nil, "folders", len(folders))
	if s.automation != nil {
		s.automation.Nudge()
	}
	s.getWatchFolders(w, r)
}

func (s *Server) validWatchFolders(list []protocol.WatchFolder) ([]automation.WatchFolder, error) {
	if len(list) > maxWatchFolders {
		return nil, fmt.Errorf("at most %d watched folders", maxWatchFolders)
	}
	if len(list) > 0 && s.roots.Empty() {
		return nil, errors.New("set download_roots in the server config first: watched folders must be inside them")
	}
	folders := make([]automation.WatchFolder, 0, len(list))
	for _, f := range list {
		path := strings.TrimSpace(f.Path)
		if !filepath.IsAbs(path) || strings.ContainsAny(path, "\x00\r\n") {
			return nil, fmt.Errorf("%q: a watched folder must be an absolute path", f.Path)
		}
		path = filepath.Clean(path)
		if _, _, err := s.roots.Resolve(path); err != nil {
			return nil, fmt.Errorf("%s: a watched folder must be inside a download root", path)
		}
		if filepath.Base(path) == automation.AddedFolder {
			return nil, fmt.Errorf("%s: that is where added files go", path)
		}
		for _, other := range folders {
			if other.Path == path {
				return nil, fmt.Errorf("%s is listed twice", path)
			}
		}
		options, err := validAddOptions(protocol.AddOptions{Directory: strings.TrimSpace(f.Destination), Label: strings.TrimSpace(f.Label), Tags: f.Tags})
		if err != nil {
			return nil, fmt.Errorf("%s: %w", path, err)
		}
		folders = append(folders, automation.WatchFolder{
			Path: path, Label: options.Label, Destination: options.Directory, Tags: options.Tags, Start: f.Start, Delete: f.Delete,
		})
	}
	return folders, nil
}

// addWatched adds one file from a watched folder through the normal add path.
func (s *Server) addWatched(ctx context.Context, file automation.WatchFile) error {
	start := file.Folder.Start
	options, err := validAddOptions(protocol.AddOptions{
		Directory: file.Folder.Destination, Label: file.Folder.Label, Tags: file.Folder.Tags, Start: &start,
	})
	if err != nil {
		return err
	}
	item := addItem{source: file.Name, raw: file.Torrent, magnet: file.Magnet}
	result, hashes, err := s.addItems(ctx, options, []addItem{item})
	if err != nil {
		return err
	}
	s.log.Info("audit", "user", automation.User, "address", "server", "action", "add", "count", len(hashes), "hashes", hashes,
		"watch_folder", file.Folder.Path, "file", file.Name)
	if len(result.Failed) > 0 {
		fault := result.Failed[0].Fault
		if strings.HasPrefix(fault, "already added") {
			return nil // added meanwhile; the file can go
		}
		return errors.New(fault)
	}
	s.daemon.engine.Record(engine.Info, file.Hash, automation.User, fmt.Sprintf("Added from the watched folder %s (%s)", file.Folder.Path, file.Name))
	return nil
}
