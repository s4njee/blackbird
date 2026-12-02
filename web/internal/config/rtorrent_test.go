package config

import (
	"path/filepath"
	"strings"
	"testing"
)

func TestManagedRtorrentDefaults(t *testing.T) {
	clearListenEnv(t)
	home := t.TempDir()
	t.Setenv("HOME", home)
	t.Setenv("XDG_STATE_HOME", filepath.Join(home, "state"))
	cfg, err := Load(writeConfig(t, t.TempDir(), ``))
	if err != nil {
		t.Fatal(err)
	}
	r := cfg.Rtorrent
	if !cfg.ManagesRtorrent() || r.Port != 51413 || r.Downloads != filepath.Join(home, "Downloads") ||
		r.Dir != filepath.Join(home, "state", "blackbird", "rtorrent") || !On(r.DHT) || !On(r.PEX) {
		t.Errorf("defaults: managed %v, %+v", cfg.ManagesRtorrent(), r)
	}
	if len(cfg.DownloadRoots) != 1 || cfg.DownloadRoots[0] != r.Downloads {
		t.Errorf("download roots = %v, want the downloads folder", cfg.DownloadRoots)
	}

	cfg, err = Load(writeConfig(t, t.TempDir(), "[rtorrent]\ndownloads = \"~/Torrents\"\nport = 6881\ndht = false\n"))
	if err != nil {
		t.Fatal(err)
	}
	if cfg.Rtorrent.Downloads != filepath.Join(home, "Torrents") || cfg.Rtorrent.Port != 6881 || On(cfg.Rtorrent.DHT) {
		t.Errorf("configured: %+v", cfg.Rtorrent)
	}

	for text, want := range map[string]string{
		"[rtorrent]\nport = 80\n":         "port 80",
		"[rtorrent]\ndownloads = \"/\"\n": "filesystem root",
	} {
		if _, err := Load(writeConfig(t, t.TempDir(), text)); err == nil || !strings.Contains(err.Error(), want) {
			t.Errorf("%q: error %v, want %q", text, err, want)
		}
	}

	// A [daemon] url, or managed = false, means no managed rtorrent.
	for _, text := range []string{"[daemon]\nurl = \"scgi://127.0.0.1:5000\"\n", "[rtorrent]\nmanaged = false\n"} {
		cfg, err := Load(writeConfig(t, t.TempDir(), text))
		if err != nil {
			t.Fatal(err)
		}
		if cfg.ManagesRtorrent() || len(cfg.DownloadRoots) != 0 {
			t.Errorf("%q: managed %v, roots %v", text, cfg.ManagesRtorrent(), cfg.DownloadRoots)
		}
	}
}
