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
	"sync"
	"syscall"
	"time"
	"unicode"

	"blackbird/web/internal/engine"
	"blackbird/web/internal/fsops"
	"blackbird/web/internal/httpx"
	"blackbird/web/internal/settings"
	"blackbird/web/protocol"
)

const (
	diskInterval   = time.Minute
	maxDiskFolders = 24
	maxDiskPaths   = 64
	gib            = uint64(1 << 30)
)

type diskMonitor struct {
	mu      sync.Mutex
	wake    chan struct{}
	checked *time.Time
	volumes []protocol.DiskSpaceVolume
	low     map[string]protocol.DiskSpaceVolume
	// Injected by tests. Production always reads locally mounted directories.
	usage func(string) (device, total, free uint64, err error)
}

func newDiskMonitor() diskMonitor {
	return diskMonitor{wake: make(chan struct{}, 1), low: make(map[string]protocol.DiskSpaceVolume), usage: diskUsage}
}

func (st *stateStore) diskSettings() protocol.DiskSpaceSettings {
	st.mu.Lock()
	defer st.mu.Unlock()
	if p := st.data.DiskSpace; p != nil {
		copy := *p
		copy.Folders = append([]string{}, p.Folders...)
		return copy
	}
	return protocol.DiskSpaceSettings{Automatic: true, MinimumPct: 10, Folders: []string{}}
}

func sameDiskSettings(a, b protocol.DiskSpaceSettings) bool {
	return a.Enabled == b.Enabled && a.Automatic == b.Automatic && a.MinimumGiB == b.MinimumGiB && a.MinimumPct == b.MinimumPct && slices.Equal(a.Folders, b.Folders)
}

func (s *Server) diskView() protocol.DiskSpaceView {
	s.disk.mu.Lock()
	defer s.disk.mu.Unlock()
	return protocol.DiskSpaceView{Settings: s.state.diskSettings(), Checked: s.disk.checked, Volumes: append([]protocol.DiskSpaceVolume{}, s.disk.volumes...)}
}

func (s *Server) getDiskSpace(w http.ResponseWriter, _ *http.Request) {
	httpx.WriteJSON(w, http.StatusOK, s.diskView())
}

func (s *Server) validateDiskSettings(config protocol.DiskSpaceSettings) (protocol.DiskSpaceSettings, error) {
	if config.MinimumPct > 99 || config.MinimumGiB > 1_000_000 {
		return config, errors.New("use 0–99 percent and 0–1,000,000 GiB")
	}
	if config.Enabled && config.MinimumPct == 0 && config.MinimumGiB == 0 {
		return config, errors.New("set at least one free space threshold")
	}
	if len(config.Folders) > maxDiskFolders {
		return config, fmt.Errorf("monitor up to %d additional folders", maxDiskFolders)
	}
	folders := []string{}
	for _, original := range config.Folders {
		path := strings.TrimSpace(original)
		if path == "" {
			continue
		}
		if len(path) > 4096 || !filepath.IsAbs(path) || strings.IndexFunc(path, unicode.IsControl) >= 0 {
			return config, errors.New("enter absolute folder paths without control characters")
		}
		path = filepath.Clean(path)
		if _, _, err := s.roots.Resolve(path); err != nil {
			return config, fmt.Errorf("additional folders must be inside the server's download roots: %s", path)
		}
		if !slices.Contains(folders, path) {
			folders = append(folders, path)
		}
	}
	if config.Enabled && !config.Automatic && len(folders) == 0 {
		return config, errors.New("choose automatic locations or add a folder")
	}
	config.Folders = folders
	return config, nil
}

func (s *Server) putDiskSpace(w http.ResponseWriter, r *http.Request) {
	var input protocol.DiskSpaceSettings
	if !httpx.DecodeJSON(w, r, &input) {
		return
	}
	config, err := s.validateDiskSettings(input)
	if err != nil {
		httpx.Error(w, http.StatusBadRequest, "%v", err)
		return
	}
	s.disk.mu.Lock()
	before := s.state.diskSettings()
	if !sameDiskSettings(before, config) {
		s.state.mu.Lock()
		old := s.state.data.DiskSpace
		s.state.data.DiskSpace = &config
		err = s.state.saveLocked()
		if err != nil {
			s.state.data.DiskSpace = old
		}
		s.state.mu.Unlock()
		if err == nil {
			s.disk.checked, s.disk.volumes = nil, nil
			if !config.Enabled || config.MinimumGiB != before.MinimumGiB || config.MinimumPct != before.MinimumPct {
				clear(s.disk.low)
			}
		}
	}
	s.disk.mu.Unlock()
	if err != nil {
		httpx.Error(w, http.StatusInternalServerError, "could not save disk space settings")
		return
	}
	s.audit(r, "disk-space-settings", nil, "enabled", config.Enabled, "folders", len(config.Folders))
	select {
	case s.disk.wake <- struct{}{}:
	default:
	}
	s.getDiskSpace(w, r)
}

func diskUsage(path string) (uint64, uint64, uint64, error) {
	info, err := os.Stat(path)
	if err != nil {
		return 0, 0, 0, err
	}
	stat, ok := info.Sys().(*syscall.Stat_t)
	if !ok || !info.IsDir() {
		return 0, 0, 0, errors.New("not a directory")
	}
	total, free, err := fsops.Usage(path)
	return uint64(stat.Dev), total, free, err
}

func (s *Server) diskPaths(config protocol.DiskSpaceSettings) []string {
	paths := append([]string{}, config.Folders...)
	if !config.Automatic || s.roots.Empty() {
		return paths
	}
	add := func(path string, trusted bool) {
		if len(paths) >= maxDiskPaths || !filepath.IsAbs(path) {
			return
		}
		path = filepath.Clean(path)
		if slices.Contains(paths, path) {
			return
		}
		if !trusted {
			// Cheap lexical filter for torrented paths. Every sample is resolved again.
			if !slices.ContainsFunc(s.cfg.DownloadRoots, func(root string) bool {
				rel, err := filepath.Rel(root, path)
				return err == nil && filepath.IsLocal(rel)
			}) {
				return
			}
		}
		paths = append(paths, path)
	}
	for _, root := range s.cfg.DownloadRoots {
		add(root, true)
	}
	if dir, ok := s.state.value(settings.IncompleteDir); ok {
		if path, ok := dir.(string); ok {
			add(path, false)
		}
	}
	snapshot := s.source.Snapshot()
	add(snapshot.Global.DefaultDirectory, false)
	for _, row := range snapshot.Rows {
		if len(paths) >= maxDiskPaths {
			break
		}
		if !row.Flags.Has(engine.HasStatic) || row.Flags.Has(engine.Complete) {
			continue
		}
		dir := row.Directory
		if row.Flags.Has(engine.MultiFile) && dir != "" {
			dir = filepath.Dir(dir)
		}
		add(dir, false)
	}
	return paths
}

// A warning re-arms after both thresholds recover with some headroom. Use the
// available (unprivileged) bytes for both checks and don't round to a percent first.
func diskLow(config protocol.DiskSpaceSettings, total, free uint64, wasLow bool) bool {
	percent, threshold := float64(config.MinimumPct), uint64(config.MinimumGiB)*gib
	if wasLow {
		if percent > 0 {
			percent = min(100, percent+2)
		}
		if threshold > 0 {
			threshold += min(gib, threshold/10)
		}
	}
	return (threshold > 0 && free < threshold) || (percent > 0 && 100*float64(free)/float64(total) < percent)
}

func (s *Server) sampleDiskSpace(ctx context.Context, config protocol.DiskSpaceSettings) {
	volumes := []protocol.DiskSpaceVolume{}
	devices := map[string]int{}
	for _, path := range s.diskPaths(config) {
		if ctx.Err() != nil {
			return
		}
		resolved, _, err := s.roots.Resolve(path)
		var device, total, free uint64
		if err == nil {
			device, total, free, err = s.disk.usage(resolved)
		}
		if err != nil || total == 0 {
			volumes = append(volumes, protocol.DiskSpaceVolume{ID: "path:" + path, Paths: []string{path}, Status: "unavailable"})
			continue
		}
		id := fmt.Sprintf("device:%x", device)
		if i, found := devices[id]; found {
			v := &volumes[i]
			v.Paths = append(v.Paths, path)
			if free < *v.Free {
				v.Total, v.Free = &total, &free
			}
			continue
		}
		devices[id] = len(volumes)
		volumes = append(volumes, protocol.DiskSpaceVolume{ID: id, Paths: []string{path}, Free: &free, Total: &total})
	}
	s.disk.mu.Lock()
	if !sameDiskSettings(config, s.state.diskSettings()) || ctx.Err() != nil {
		s.disk.mu.Unlock()
		return
	}
	var warnings, recoveries []protocol.DiskSpaceVolume
	for i := range volumes {
		v := &volumes[i]
		if v.Status == "unavailable" {
			continue
		}
		_, wasLow := s.disk.low[v.ID]
		if diskLow(config, *v.Total, *v.Free, wasLow) {
			v.Status = "low"
			if !wasLow {
				warnings = append(warnings, *v)
			}
			s.disk.low[v.ID] = *v
		} else {
			v.Status = "ok"
			if wasLow {
				recoveries = append(recoveries, *v)
				delete(s.disk.low, v.ID)
			}
		}
	}
	// A transient unavailable folder does not arm a second warning. Drop latches
	// for folders removed from monitoring, or mounted onto a different device.
	for id, previous := range s.disk.low {
		if _, present := devices[id]; present {
			continue
		}
		if !slices.ContainsFunc(volumes, func(v protocol.DiskSpaceVolume) bool {
			return v.Status == "unavailable" && slices.Contains(previous.Paths, v.Paths[0])
		}) {
			delete(s.disk.low, id)
		}
	}
	now := time.Now().UTC()
	s.disk.checked, s.disk.volumes = &now, volumes
	s.disk.mu.Unlock()
	for _, v := range warnings {
		s.log.Warn("Low disk space", "reason", diskNote(v))
	}
	for _, v := range recoveries {
		s.log.Info("Disk space recovered", "reason", diskNote(v))
	}
}

func diskNote(v protocol.DiskSpaceVolume) string {
	return fmt.Sprintf("%s has %.2f GiB free (%.1f%%)", v.Paths[0], float64(*v.Free)/float64(gib), 100*float64(*v.Free)/float64(*v.Total))
}

func (s *Server) runDiskSpace(ctx context.Context) {
	tick := time.NewTicker(diskInterval)
	defer tick.Stop()
	for {
		if config := s.state.diskSettings(); config.Enabled {
			s.sampleDiskSpace(ctx, config)
		}
		select {
		case <-ctx.Done():
			return
		case <-tick.C:
		case <-s.disk.wake:
		}
	}
}
