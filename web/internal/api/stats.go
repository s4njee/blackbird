package api

import (
	"encoding/json"
	"errors"
	"io/fs"
	"net/http"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"sync"

	"blackbird/web/internal/auth"
	"blackbird/web/internal/detail"
	"blackbird/web/internal/engine"
	"blackbird/web/internal/fsops"
	"blackbird/web/internal/httpx"
	"blackbird/web/protocol"
)

func (s *Server) stats(w http.ResponseWriter, r *http.Request) {
	snapshot := s.source.Snapshot()
	result := protocol.Stats{
		Volumes: []protocol.Volume{}, Labels: []protocol.LabelUsage{},
		Downloaded: snapshot.Global.DownTotal, Uploaded: snapshot.Global.UpTotal,
	}
	for _, volume := range s.cfg.Volumes {
		entry := protocol.Volume{Path: volume.Path, Name: volume.Name}
		if total, free, err := fsops.Usage(volume.Path); err == nil {
			entry.Total, entry.Free = &total, &free
		}
		result.Volumes = append(result.Volumes, entry)
	}
	for label, totals := range snapshot.Aggregates.ByLabel {
		result.Labels = append(result.Labels, protocol.LabelUsage{Label: label, Bytes: totals.Size})
	}
	slices.SortFunc(result.Labels, func(a, b protocol.LabelUsage) int {
		if a.Bytes != b.Bytes {
			if a.Bytes > b.Bytes {
				return -1
			}
			return 1
		}
		if a.Label < b.Label {
			return -1
		}
		return 1
	})
	httpx.WriteJSON(w, http.StatusOK, result)
}

// prefsStore keeps each user's console preferences in one JSON file next to
// the users file.
type prefsStore struct {
	path string
	mu   sync.Mutex
}

var knownAccent = regexp.MustCompile(`^#[0-9a-fA-F]{6}$`)

func validPrefs(p protocol.Preferences) error {
	if p.Columns != nil && len(*p.Columns) > 40 {
		return errors.New("at most 40 columns")
	}
	if p.Accent != nil && !knownAccent.MatchString(*p.Accent) {
		return errors.New("accent is a #rrggbb colour")
	}
	if p.DetailTab != nil {
		if _, ok := detail.EngineTab(detail.Tab(*p.DetailTab)); !ok {
			return errors.New("unknown detail tab")
		}
	}
	if p.Filters != nil {
		if _, err := compileFilter(*p.Filters); err != nil {
			return err
		}
	}
	if p.LabelColors != nil {
		for label, color := range *p.LabelColors {
			if len(label) == 0 || len(label) > 200 || !slices.Contains([]string{"accent", "up", "warn", "apps", "error", "neutral"}, color) {
				return errors.New("invalid label color")
			}
		}
	}
	if p.TagColors != nil {
		for tag, color := range *p.TagColors {
			if engine.ValidTag(tag) != nil || !slices.Contains([]string{"accent", "up", "warn", "apps", "error", "neutral"}, color) {
				return errors.New("invalid tag color")
			}
		}
	}
	if p.LabelPaths != nil {
		for label, path := range *p.LabelPaths {
			if len(label) > 200 || !filepath.IsAbs(path) {
				return errors.New("label paths must be absolute")
			}
		}
	}
	if p.LabelIncomplete != nil {
		for label, path := range *p.LabelIncomplete {
			if len(label) > 200 || !filepath.IsAbs(path) || filepath.Clean(path) != path {
				return errors.New("incomplete folders must be clean absolute paths")
			}
		}
	}
	if p.DetailHeight != nil && *p.DetailHeight > 10000 || p.SidebarWidth != nil && *p.SidebarWidth > 10000 {
		return errors.New("sizes are at most 10000 pixels")
	}
	return nil
}

func (ps *prefsStore) load() (map[string]protocol.Preferences, error) {
	all := map[string]protocol.Preferences{}
	data, err := os.ReadFile(ps.path)
	if errors.Is(err, fs.ErrNotExist) {
		return all, nil
	}
	if err != nil {
		return nil, err
	}
	return all, json.Unmarshal(data, &all)
}

func (ps *prefsStore) save(all map[string]protocol.Preferences) error {
	data, err := json.Marshal(all)
	if err != nil {
		return err
	}
	if err := os.MkdirAll(filepath.Dir(ps.path), 0o700); err != nil {
		return err
	}
	tmp := ps.path + ".tmp"
	if err := os.WriteFile(tmp, data, 0o600); err != nil {
		return err
	}
	return os.Rename(tmp, ps.path)
}

func (s *Server) getPrefs(w http.ResponseWriter, r *http.Request) {
	principal, _ := auth.PrincipalFrom(r.Context())
	s.prefs.mu.Lock()
	all, err := s.prefs.load()
	s.prefs.mu.Unlock()
	if err != nil {
		httpx.Error(w, http.StatusInternalServerError, "could not read preferences")
		return
	}
	httpx.WriteJSON(w, http.StatusOK, all[principal.Name])
}

// putPrefs replaces (PUT) or merges (PATCH) the user's preferences.
func (s *Server) putPrefs(replace bool) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		var update protocol.Preferences
		if !httpx.DecodeJSON(w, r, &update) {
			return
		}
		if err := validPrefs(update); err != nil {
			httpx.Error(w, http.StatusBadRequest, "%v", err)
			return
		}
		principal, _ := auth.PrincipalFrom(r.Context())
		s.prefs.mu.Lock()
		defer s.prefs.mu.Unlock()
		all, err := s.prefs.load()
		if err != nil {
			httpx.Error(w, http.StatusInternalServerError, "could not read preferences")
			return
		}
		merged := update
		if !replace {
			merged = all[principal.Name]
			mergePrefs(&merged, update)
		}
		all[principal.Name] = merged
		if err := s.prefs.save(all); err != nil {
			httpx.Error(w, http.StatusInternalServerError, "could not save preferences")
			return
		}
		httpx.WriteJSON(w, http.StatusOK, merged)
	}
}

func mergePrefs(into *protocol.Preferences, from protocol.Preferences) {
	if from.Columns != nil {
		into.Columns = from.Columns
	}
	if from.Accent != nil {
		into.Accent = from.Accent
	}
	if from.Sort != nil {
		into.Sort = from.Sort
	}
	if from.Descending != nil {
		into.Descending = from.Descending
	}
	if from.Sidebar != nil {
		into.Sidebar = from.Sidebar
	}
	if from.DetailHeight != nil {
		into.DetailHeight = from.DetailHeight
	}
	if from.DetailOpen != nil {
		into.DetailOpen = from.DetailOpen
	}
	if from.FacetedCounts != nil {
		into.FacetedCounts = from.FacetedCounts
	}
	if from.ConfirmRemove != nil {
		into.ConfirmRemove = from.ConfirmRemove
	}
	if from.Notifications != nil {
		into.Notifications = from.Notifications
	}
	if from.LabelColors != nil {
		into.LabelColors = from.LabelColors
	}
	if from.LabelPaths != nil {
		into.LabelPaths = from.LabelPaths
	}
	if from.LabelIncomplete != nil {
		into.LabelIncomplete = from.LabelIncomplete
	}
	if from.TagColors != nil {
		into.TagColors = from.TagColors
	}
	if from.SidebarWidth != nil {
		into.SidebarWidth = from.SidebarWidth
	}
	if from.DetailTab != nil {
		into.DetailTab = from.DetailTab
	}
	if from.Filters != nil {
		into.Filters = from.Filters
	}
}
