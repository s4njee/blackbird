package api

import (
	"context"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"
	"time"

	"blackbird/web/internal/config"
	"blackbird/web/protocol"
)

func TestDiskSpaceWorkerChecksSavedRootsWithoutADaemonOrBrowser(t *testing.T) {
	cfg := testConfig(t)
	cfg.DownloadRoots = []string{t.TempDir()}
	state, err := openState(cfg.StateFile)
	if err != nil {
		t.Fatal(err)
	}
	state.data.DiskSpace = &protocol.DiskSpaceSettings{Enabled: true, Automatic: true, MinimumGiB: 1_000_000, Folders: []string{}}
	if err := state.saveLocked(); err != nil {
		t.Fatal(err)
	}
	s := newTestServer(t, cfg, Options{NoAuth: true})
	ctx, cancel := context.WithCancel(t.Context())
	done := make(chan struct{})
	go func() { defer close(done); s.runDiskSpace(ctx) }()
	t.Cleanup(func() { cancel(); <-done })
	deadline := time.Now().Add(2 * time.Second)
	for view := s.diskView(); view.Checked == nil || len(view.Volumes) != 1; view = s.diskView() {
		if time.Now().After(deadline) {
			t.Fatalf("failed to check saved download roots: %+v", view)
		}
		time.Sleep(5 * time.Millisecond)
	}
	view := s.diskView()
	if view.Volumes[0].Status != "low" || view.Volumes[0].Total == nil || !slices.Equal(view.Volumes[0].Paths, cfg.DownloadRoots) {
		t.Fatalf("unexpected filesystem sample %+v", view)
	}
}

func TestDiskSpaceSettingsAndFilesystemEpisodes(t *testing.T) {
	root := t.TempDir()
	h := newHarness(t, 0, func(c *config.Config) { c.DownloadRoots = []string{root} })
	alias := filepath.Join(root, "album")
	missing := filepath.Join(root, "offline")
	if err := os.Mkdir(alias, 0755); err != nil {
		t.Fatal(err)
	}
	path := "/api/v1/disk-space"
	var view protocol.DiskSpaceView
	h.get(path).decode(t, &view)
	if view.Settings.Enabled || !view.Settings.Automatic || view.Settings.MinimumPct != 10 {
		t.Fatalf("defaults %+v", view)
	}
	for _, invalid := range []string{
		`{"enabled":true,"automatic":true,"minimumGiB":0,"minimumPercent":0,"folders":[]}`,
		`{"enabled":true,"automatic":true,"minimumPercent":100,"folders":[]}`,
		`{"enabled":true,"automatic":true,"minimumPercent":10,"folders":["/"]}`,
		`{"enabled":true,"automatic":false,"minimumPercent":10,"folders":[]}`,
	} {
		if r := h.put(path, invalid); r.status != 400 {
			t.Fatalf("validation accepted %s: %d %s", invalid, r.status, r.body)
		}
	}
	settings := fmt.Sprintf(`{"enabled":true,"automatic":true,"minimumGiB":5,"minimumPercent":10,"folders":[%q,%q,%q]}`, alias, missing, alias)
	result := h.put(path, settings)
	if result.status != 200 {
		t.Fatalf("save %d %s", result.status, result.body)
	}
	result.decode(t, &view)
	if len(view.Settings.Folders) != 2 {
		t.Fatalf("duplicate folder wasn't removed: %+v", view)
	}
	reopened, err := openState(h.server.cfg.StateFile)
	if err != nil || !sameDiskSettings(view.Settings, reopened.diskSettings()) {
		t.Fatalf("configuration didn't persist: %v", err)
	}

	var capacity uint64 = 100 * gib
	free := 9 * gib
	accessible := true
	h.server.disk.usage = func(path string) (uint64, uint64, uint64, error) {
		if !accessible || path == missing {
			return 0, 0, 0, errors.New("mount unavailable")
		}
		return 44, capacity, free, nil
	}
	check := func(want string) protocol.DiskSpaceVolume {
		t.Helper()
		h.server.sampleDiskSpace(t.Context(), h.server.state.diskSettings())
		response := h.get(path)
		conforms(t, "DiskSpaceView", response.body)
		response.decode(t, &view)
		if view.Checked == nil || len(view.Volumes) != 2 {
			t.Fatalf("bad snapshot: %+v", view)
		}
		if !strings.Contains(string(response.body), `"status":"unavailable","free":null,"total":null`) {
			t.Fatal("unreadable location didn't report unavailable")
		}
		for _, volume := range view.Volumes {
			if len(volume.Paths) == 2 {
				if volume.Status != want || *volume.Free != free {
					t.Fatalf("volume %+v want %s", volume, want)
				}
				return volume
			}
			if volume.Status != "unavailable" || volume.Free != nil {
				t.Fatalf("unreadable location read as healthy/low: %+v", volume)
			}
		}
		t.Fatal("same-device paths were not grouped")
		return protocol.DiskSpaceVolume{}
	}
	check("low")
	check("low")
	accessible = false
	h.server.sampleDiskSpace(t.Context(), h.server.state.diskSettings())
	accessible = true
	free = 11 * gib
	check("low") // In the hysteresis band, including after a transient failed sample.
	free = 12 * gib
	check("ok")
	capacity, free = 20*gib, 4*gib // Percent healthy, absolute threshold not healthy.
	check("low")
	if log := h.logs.String(); strings.Count(log, "msg=\"Low disk space\"") != 2 || strings.Count(log, "msg=\"Disk space recovered\"") != 1 {
		t.Fatalf("unexpected warning transitions: %s", log)
	}
	if r := h.put(path, `{"enabled":false,"automatic":true,"minimumPercent":10,"folders":[]}`); r.status != 200 {
		t.Fatal(string(r.body))
	}
	h.get(path).decode(t, &view)
	if view.Settings.Enabled || len(view.Volumes) != 0 {
		t.Fatalf("disabling left warnings active: %+v", view)
	}
}

func TestDiskSpaceDoesNotSampleAFolderThatMovesOutsideItsRoot(t *testing.T) {
	root := t.TempDir()
	configured := filepath.Join(root, "extra")
	if err := os.Mkdir(configured, 0755); err != nil {
		t.Fatal(err)
	}
	cfg := testConfig(t)
	cfg.DownloadRoots = []string{root}
	s := newTestServer(t, cfg, Options{NoAuth: true})
	v := protocol.DiskSpaceSettings{Enabled: true, MinimumPct: 10, Folders: []string{configured}}
	if _, err := s.validateDiskSettings(v); err != nil {
		t.Fatal(err)
	}
	s.state.data.DiskSpace = &v
	if err := os.Remove(configured); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink(t.TempDir(), configured); err != nil {
		t.Fatal(err)
	}
	s.disk.usage = func(string) (uint64, uint64, uint64, error) {
		t.Fatal("sampled outside the configured roots")
		return 0, 0, 0, nil
	}
	s.sampleDiskSpace(t.Context(), v)
	if view := s.diskView(); len(view.Volumes) != 1 || view.Volumes[0].Status != "unavailable" {
		t.Fatalf("view %+v", view)
	}
}
