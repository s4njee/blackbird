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
	out.Folders = append(out.Folders, s.state.watchFolders()...)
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
		path, _, err := s.roots.Resolve(path)
		if err != nil {
			return nil, fmt.Errorf("%s: a watched folder must be inside a download root", f.Path)
		}
		if slices.Contains(strings.Split(path, string(filepath.Separator)), automation.AddedFolder) {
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
		f.Path, f.Label, f.Destination, f.Tags = path, options.Label, options.Directory, options.Tags
		f.CompletedDestination = strings.TrimSpace(f.CompletedDestination)
		if (f.MirrorPath || f.LabelFromPath) && !f.Recursive {
			return nil, fmt.Errorf("%s: enable recursive watching to mirror paths or use folder labels", path)
		}
		if f.CompletedDestination != "" && (strings.ContainsAny(f.CompletedDestination, "\x00\r\n") || !s.insideRoots(f.CompletedDestination)) {
			return nil, fmt.Errorf("%s: completion destination must be inside a download root", path)
		}
		if (f.MirrorPath || f.CompletedDestination != "") && f.Destination != "" && !s.insideRoots(f.Destination) {
			return nil, fmt.Errorf("%s: download destination must be inside a download root", path)
		}
		folders = append(folders, f)
	}
	return folders, nil
}

func (s *Server) watchRoute(ctx context.Context, folder automation.WatchFolder, name string) (protocol.WatchRoute, error) {
	if folder.Destination == "" {
		place := s.placementFor(ctx, protocol.AddOptions{})
		folder.Destination = place.finalDir
		if place.incomplete != "" {
			folder.Destination = place.incomplete
			if folder.CompletedDestination == "" {
				folder.CompletedDestination = place.finalDir
			}
		}
	}
	route, err := automation.Route(folder, name)
	if err != nil {
		return route, err
	}
	if folder.MirrorPath || route.CompletedDestination != "" {
		if route.Destination == "" {
			return route, errors.New("rtorrent has not reported its default directory")
		}
		for _, path := range []string{route.Destination, route.CompletedDestination} {
			if path != "" && !s.insideRoots(path) {
				return route, fmt.Errorf("%s is outside the configured download roots", path)
			}
		}
	}
	if route.CompletedDestination != "" && filepath.Clean(route.Destination) == filepath.Clean(route.CompletedDestination) {
		route.CompletedDestination = ""
	}
	return route, nil
}

func (s *Server) previewWatchFolder(w http.ResponseWriter, r *http.Request) {
	var request protocol.WatchPreview
	if !httpx.DecodeJSON(w, r, &request) {
		return
	}
	folders, err := s.validWatchFolders([]protocol.WatchFolder{request.Folder})
	if err == nil {
		var route protocol.WatchRoute
		route, err = s.watchRoute(r.Context(), folders[0], strings.TrimSpace(request.RelativePath))
		if err == nil {
			httpx.WriteJSON(w, http.StatusOK, route)
			return
		}
	}
	httpx.Error(w, http.StatusBadRequest, "%v", err)
}

const maxWatchHistory = 200

func (s *Server) recordWatchImport(result protocol.WatchImport) {
	st := s.state
	st.mu.Lock()
	defer st.mu.Unlock()
	history := st.data.WatchHistory
	match := slices.IndexFunc(history, func(previous protocol.WatchImport) bool {
		return previous.Folder == result.Folder && previous.File == result.File &&
			previous.Hash == result.Hash && previous.Status == result.Status
	})
	if match != -1 {
		prev := history[match]
		if result.Status == "failed" && prev.Message == result.Message {
			return
		}
		history = slices.Delete(history, match, match+1)
	}
	history = slices.Insert(history, 0, result)
	if len(history) > maxWatchHistory {
		clear(history[maxWatchHistory:])
		history = history[:maxWatchHistory]
	}
	level := "info"
	if result.Status == "failed" {
		level = "error"
	} else if result.Status == "skipped" {
		level = "warn"
	}
	s.journal.Append(protocol.SystemLogEntry{At: result.At, Source: "automation", Level: level, Hash: result.Hash,
		Summary: "Watch folder import", Message: fmt.Sprintf("Watch folder · %s · %s — %s", result.Status, result.File, result.Message)})
	st.data.WatchHistory = history
	if err := st.saveLocked(); err != nil {
		s.log.Warn("save watch history", "error", err)
	}
}

func (s *Server) getWatchHistory(w http.ResponseWriter, _ *http.Request) {
	s.state.mu.Lock()
	imports := append([]protocol.WatchImport{}, s.state.data.WatchHistory...)
	s.state.mu.Unlock()
	httpx.WriteJSON(w, http.StatusOK, protocol.WatchHistory{Imports: imports})
}

// addWatched adds one file from a watched folder through the normal add path.
func (s *Server) addWatched(ctx context.Context, file automation.WatchFile) error {
	start := file.Folder.Start
	options, err := validAddOptions(protocol.AddOptions{
		Directory: file.Route.Destination, Label: file.Route.Label, Tags: file.Folder.Tags, Start: &start,
	})
	if err != nil {
		return err
	}
	item := addItem{source: file.Name, raw: file.Torrent, magnet: file.Magnet}
	var override *placement
	if file.Route.CompletedDestination != "" {
		override = &placement{incomplete: file.Route.Destination, finalDir: file.Route.CompletedDestination, final: file.Route.CompletedDestination}
	}
	result, hashes, err := s.addPlacedItems(ctx, options, []addItem{item}, override, true)
	if err != nil {
		return err
	}
	s.log.Info("audit", "user", automation.User, "address", "server", "action", "add", "count", len(hashes), "hashes", hashes,
		"watch_folder", file.Folder.Path, "file", file.Name)
	if len(result.Failed) > 0 {
		fault := result.Failed[0].Fault
		if strings.HasPrefix(fault, "already added") {
			return automation.ErrWatchDuplicate // added meanwhile; the file can go
		}
		return errors.New(fault)
	}
	s.daemon.engine.Record(engine.Info, file.Hash, automation.User, fmt.Sprintf("Added from the watched folder %s (%s)", file.Folder.Path, file.Name))
	return nil
}
