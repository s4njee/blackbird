package config

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// An install from before the rename (E33.2): its state, data and config
// folders are copied to Blackbird's on the first run, and the server then
// finds its users, sessions and state in the new places.
func TestOldFoldersMigrate(t *testing.T) {
	home := t.TempDir()
	for _, name := range []string{"XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME"} {
		t.Setenv(name, filepath.Join(home, strings.ToLower(strings.TrimSuffix(strings.TrimPrefix(name, "XDG_"), "_HOME"))))
	}
	clearListenEnv(t)
	write := func(path, text string, mode os.FileMode) {
		t.Helper()
		if err := os.MkdirAll(filepath.Dir(path), 0o700); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(path, []byte(text), mode); err != nil {
			t.Fatal(err)
		}
	}
	write(filepath.Join(home, "state/rstorrent-web/sessions.json"), `{"sessions":[]}`, 0o600)
	write(filepath.Join(home, "state/rstorrent-web/state.json"), `{}`, 0o600)
	write(filepath.Join(home, "state/rstorrent-web/events.log"), "{}\n", 0o600)
	write(filepath.Join(home, "data/rstorrent-web/users.toml"), "[[user]]\n", 0o600)
	// The desktop app's own migration may have created the new state folder.
	write(filepath.Join(home, "state/blackbird/desktop/state.toml"), "", 0o600)
	// A file already in the new folder is never replaced.
	write(filepath.Join(home, "state/blackbird/state.json"), `{"new":true}`, 0o600)

	lines := MigrateFolders()
	if len(lines) != 2 || !strings.Contains(lines[0], "copied") || !strings.Contains(lines[1], "copied") {
		t.Fatalf("migration = %q", lines)
	}

	cfg, err := Load("")
	if err != nil {
		t.Fatal(err)
	}
	for _, path := range []string{cfg.Auth.UsersFile, cfg.Auth.SessionsFile, cfg.StateFile, filepath.Join(filepath.Dir(cfg.StateFile), "events.log")} {
		if !strings.Contains(path, string(filepath.Separator)+"blackbird"+string(filepath.Separator)) {
			t.Errorf("default %s isn't in a blackbird folder", path)
		}
		info, err := os.Stat(path)
		if err != nil {
			t.Fatalf("%s wasn't copied: %v", path, err)
		}
		if info.Mode().Perm() != 0o600 {
			t.Errorf("%s mode = %v", path, info.Mode().Perm())
		}
	}
	if text, _ := os.ReadFile(cfg.StateFile); string(text) != `{"new":true}` {
		t.Errorf("state.json was replaced: %s", text)
	}
	if _, err := os.Stat(filepath.Join(home, "state/rstorrent-web/sessions.json")); err != nil {
		t.Errorf("the old folder should stay: %v", err)
	}

	// Done once: a file removed from the new folder doesn't come back.
	if err := os.Remove(cfg.Auth.SessionsFile); err != nil {
		t.Fatal(err)
	}
	if lines := MigrateFolders(); len(lines) != 0 {
		t.Errorf("second run = %q", lines)
	}
	if _, err := os.Stat(cfg.Auth.SessionsFile); err == nil {
		t.Error("sessions.json came back")
	}
}

func TestOldEnvironmentNames(t *testing.T) {
	clearListenEnv(t)
	t.Setenv("RSTORRENT_WEB_LISTEN", "127.0.0.1:8099")
	t.Setenv("RSTORRENT_WEB_BASE_PATH", "/rt")
	cfg, err := Load(writeConfig(t, t.TempDir(), ``))
	if err != nil {
		t.Fatal(err)
	}
	if cfg.Listen != "127.0.0.1:8099" || cfg.BasePath != "/rt" {
		t.Errorf("listen %q base %q", cfg.Listen, cfg.BasePath)
	}
	warnings := strings.Join(cfg.Warnings(), "\n")
	if !strings.Contains(warnings, "RSTORRENT_WEB_LISTEN is now BLACKBIRD_LISTEN") || !strings.Contains(warnings, "RSTORRENT_WEB_BASE_PATH is now BLACKBIRD_BASE_PATH") {
		t.Errorf("warnings = %s", warnings)
	}

	// The new name wins, without a warning.
	t.Setenv("BLACKBIRD_LISTEN", "127.0.0.1:8100")
	cfg, err = Load(writeConfig(t, t.TempDir(), ``))
	if err != nil {
		t.Fatal(err)
	}
	if cfg.Listen != "127.0.0.1:8100" || strings.Contains(strings.Join(cfg.Warnings(), "\n"), "LISTEN") {
		t.Errorf("listen %q, warnings %q", cfg.Listen, cfg.Warnings())
	}
}

// clearListenEnv unsets the variables Load reads, under both names.
func clearListenEnv(t *testing.T) {
	t.Helper()
	for _, suffix := range []string{"LISTEN", "BASE_PATH", "DAEMON_URL"} {
		for _, name := range []string{envPrefix + suffix, oldEnvPrefix + suffix} {
			t.Setenv(name, "")
			os.Unsetenv(name)
		}
	}
}
