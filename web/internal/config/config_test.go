package config

import (
	"errors"
	"io/fs"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestLoadPrecedence(t *testing.T) {
	configHome := t.TempDir()
	t.Setenv("XDG_CONFIG_HOME", configHome)
	t.Setenv("HOME", configHome)
	t.Setenv("AppData", configHome)
	t.Setenv("RSTORRENT_WEB_LISTEN", "")
	if err := os.Unsetenv("RSTORRENT_WEB_LISTEN"); err != nil {
		t.Fatal(err)
	}

	assertListen := func(path, want string) {
		t.Helper()
		got, err := Load(path)
		if err != nil {
			t.Fatal(err)
		}
		if got.Listen != want {
			t.Errorf("Load(%q).Listen = %q, want %q", path, got.Listen, want)
		}
	}

	assertListen("", "127.0.0.1:8080")

	dir, err := os.UserConfigDir()
	if err != nil {
		t.Fatal(err)
	}
	defaultDir := filepath.Join(dir, "rstorrent-web")
	if err := os.MkdirAll(defaultDir, 0o755); err != nil {
		t.Fatal(err)
	}
	writeConfig(t, defaultDir, `listen = "127.0.0.1:8081"`)
	assertListen("", "127.0.0.1:8081")

	explicit := writeConfig(t, t.TempDir(), `listen = "127.0.0.1:8082"`)
	assertListen(explicit, "127.0.0.1:8082")

	t.Setenv("RSTORRENT_WEB_LISTEN", "[::1]:8083")
	assertListen(explicit, "[::1]:8083")
}

func TestLoadRejectsInvalidConfig(t *testing.T) {
	t.Setenv("RSTORRENT_WEB_LISTEN", "")
	if err := os.Unsetenv("RSTORRENT_WEB_LISTEN"); err != nil {
		t.Fatal(err)
	}

	for _, tc := range []struct {
		name, contents, wantError string
	}{
		{"unknown key", `lsiten = "127.0.0.1:8080"`, "unknown TOML keys: lsiten"},
		{"malformed TOML", `listen =`, "load config"},
		{"missing port", `listen = "127.0.0.1"`, "expected an address"},
		{"invalid port", `listen = "[::1]:65536"`, "expected a numeric port"},
		{"wildcard address", `listen = "0.0.0.0:8080"`, "loopback IP address"},
	} {
		t.Run(tc.name, func(t *testing.T) {
			_, err := Load(writeConfig(t, t.TempDir(), tc.contents))
			if err == nil || !strings.Contains(err.Error(), tc.wantError) {
				t.Errorf("Load error = %v, want %q", err, tc.wantError)
			}
		})
	}

	t.Run("missing explicit path", func(t *testing.T) {
		_, err := Load(filepath.Join(t.TempDir(), "missing.toml"))
		if !errors.Is(err, fs.ErrNotExist) {
			t.Errorf("Load error = %v, want an error for missing.toml", err)
		}
	})

	t.Run("empty environment override", func(t *testing.T) {
		t.Setenv("RSTORRENT_WEB_LISTEN", "")
		_, err := Load(writeConfig(t, t.TempDir(), `listen = "127.0.0.1:8080"`))
		if err == nil || !strings.Contains(err.Error(), "RSTORRENT_WEB_LISTEN") {
			t.Errorf("Load error = %v, want an error for RSTORRENT_WEB_LISTEN", err)
		}
	})
}

func writeConfig(t *testing.T, dir, contents string) string {
	t.Helper()
	path := filepath.Join(dir, "config.toml")
	if err := os.WriteFile(path, []byte(contents), 0o600); err != nil {
		t.Fatal(err)
	}
	return path
}

func TestDaemonCredentialReferences(t *testing.T) {
	t.Setenv("RSTORRENT_WEB_DAEMON_URL", "https://example.test/RPC2")
	dir := t.TempDir()
	cfg, err := Load(writeConfig(t, dir, `[daemon]
url = "https://ignored.test"
username = "rpc"
password_file = "private/password"
ca_file = "certs/ca.pem"
`))
	if err != nil {
		t.Fatal(err)
	}
	if cfg.Daemon.URL != "https://example.test/RPC2" ||
		cfg.Daemon.PasswordFile != filepath.Join(dir, "private", "password") ||
		cfg.Daemon.CAFile != filepath.Join(dir, "certs", "ca.pem") {
		t.Fatalf("unexpected daemon config: %+v", cfg.Daemon)
	}

	_, err = Load(writeConfig(t, dir, `[daemon]
username = "rpc"
password = "inline-secret"
`))
	if err == nil || !strings.Contains(err.Error(), "daemon.password") || strings.Contains(err.Error(), "inline-secret") {
		t.Fatal("config check should report the inline password key without its value")
	}
}
