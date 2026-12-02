package config

import (
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"strings"
)

// Rtorrent configures the rtorrent Blackbird runs itself when [daemon] url is
// empty (plan E35.1, ADR-0014).
type Rtorrent struct {
	// Managed turns the managed rtorrent off when false; the console then
	// shows rtorrent as disconnected until [daemon] url is set. Default true.
	Managed *bool `toml:"managed"`
	// Binary is the rtorrent to run. Default: the one bundled next to
	// blackbird (../libexec/blackbird/rtorrent), else rtorrent on PATH.
	Binary string `toml:"binary"`
	// Downloads is where torrents download to. Default ~/Downloads. It is
	// the download root when download_roots is empty.
	Downloads string `toml:"downloads"`
	// Port is the listening port for peers (and DHT), fixed so it can be
	// forwarded. Default 51413. It is the first start's value: after that the
	// port set in Settings, saved in settings.rc, wins.
	Port int `toml:"port"`
	// DHT finds peers without trackers. Default on.
	DHT *bool `toml:"dht"`
	// PEX swaps peer lists with connected peers. Default on.
	PEX *bool `toml:"pex"`

	// Dir holds the generated config, session, socket and log:
	// $XDG_STATE_HOME/blackbird/rtorrent.
	Dir string `toml:"-"`
}

// ManagesRtorrent reports whether serve runs its own rtorrent: Load set it up
// and no [daemon] url points elsewhere.
func (c Config) ManagesRtorrent() bool {
	return c.Daemon.URL == "" && On(c.Rtorrent.Managed) && c.Rtorrent.Dir != ""
}

// On reports a default-on switch.
func On(value *bool) bool { return value == nil || *value }

func (r *Rtorrent) configure(directory string) error {
	if r.Binary != "" {
		r.Binary = resolve(directory, expandHome(r.Binary))
	}
	if r.Downloads == "" {
		home, err := os.UserHomeDir()
		if err != nil {
			return fmt.Errorf("downloads: %w", err)
		}
		r.Downloads = filepath.Join(home, "Downloads")
	} else {
		r.Downloads = resolve(directory, expandHome(r.Downloads))
	}
	if r.Downloads == filepath.Dir(r.Downloads) {
		return errors.New("downloads can't be a filesystem root")
	}
	if r.Port == 0 {
		r.Port = 51413
	}
	if r.Port < 1024 || r.Port > 65535 {
		return fmt.Errorf("port %d: use 1024 to 65535", r.Port)
	}
	state, err := StateHome()
	if err != nil {
		return err
	}
	r.Dir = filepath.Join(state, Folder, "rtorrent")
	return nil
}

func expandHome(path string) string {
	if path == "~" || strings.HasPrefix(path, "~/") {
		if home, err := os.UserHomeDir(); err == nil {
			return filepath.Join(home, strings.TrimPrefix(path, "~"))
		}
	}
	return path
}
