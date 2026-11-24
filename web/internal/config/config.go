// Package config loads and validates the web server's configuration.
package config

import (
	"errors"
	"fmt"
	"io/fs"
	"net"
	"net/netip"
	"os"
	"path/filepath"
	"strconv"
	"strings"

	"github.com/pelletier/go-toml/v2"
)

type Config struct {
	Listen string `toml:"listen"`
	Daemon Daemon `toml:"daemon"`
}

// Load applies defaults, the TOML file, and environment overrides in that order.
// A missing default file is normal on the first run.
func Load(path string) (Config, error) {
	cfg := Config{Listen: "127.0.0.1:8080"}
	implicit := path == ""
	if implicit {
		dir, err := os.UserConfigDir()
		if err != nil {
			return Config{}, fmt.Errorf("locate default config: %w", err)
		}
		path = filepath.Join(dir, "rstorrent-web", "config.toml")
	}

	if err := readFile(path, &cfg); err != nil && !(implicit && errors.Is(err, fs.ErrNotExist)) {
		return Config{}, fmt.Errorf("load config %q: %w", path, err)
	}

	source := "listen"
	if value, ok := os.LookupEnv("RSTORRENT_WEB_LISTEN"); ok {
		cfg.Listen = value
		source = "RSTORRENT_WEB_LISTEN"
	}
	if err := validateListen(cfg.Listen); err != nil {
		return Config{}, fmt.Errorf("%s: %w", source, err)
	}
	if err := cfg.Daemon.configure(filepath.Dir(path)); err != nil {
		return Config{}, fmt.Errorf("daemon: %w", err)
	}
	return cfg, nil
}

func readFile(path string, cfg *Config) error {
	file, err := os.Open(path)
	if err != nil {
		return err
	}
	defer file.Close()

	err = toml.NewDecoder(file).DisallowUnknownFields().Decode(cfg)
	var unknown *toml.StrictMissingError
	if errors.As(err, &unknown) {
		keys := make([]string, 0, len(unknown.Errors))
		for _, field := range unknown.Errors {
			keys = append(keys, strings.Join(field.Key(), "."))
		}
		return fmt.Errorf("unknown TOML keys: %s", strings.Join(keys, ", "))
	}
	return err
}

func validateListen(listen string) error {
	host, port, err := net.SplitHostPort(listen)
	if err != nil {
		return errors.New("expected an address like 127.0.0.1:8080 or [::1]:8080")
	}
	addr, err := netip.ParseAddr(host)
	if err != nil || !addr.IsLoopback() || addr.Zone() != "" {
		return errors.New("expected a loopback IP address")
	}
	if _, err := strconv.ParseUint(port, 10, 16); err != nil {
		return errors.New("expected a numeric port between 0 and 65535")
	}
	return nil
}
