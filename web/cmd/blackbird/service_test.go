package main

import (
	"bytes"
	"encoding/xml"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
	"testing"
)

func TestServiceFiles(t *testing.T) {
	unit := systemdUnit("/opt/my apps/blackbird", "/home/me/.config/blackbird/config.toml")
	for _, want := range []string{
		`ExecStart="/opt/my apps/blackbird" serve --config /home/me/.config/blackbird/config.toml`,
		"Restart=on-failure", "WantedBy=default.target", "TimeoutStopSec=45",
	} {
		if !strings.Contains(unit, want+"\n") {
			t.Errorf("unit lacks %q:\n%s", want, unit)
		}
	}
	plist := launchdPlist("/Applications/Blackbird/bin/blackbird", "/Users/me/Library/Application Support/blackbird/config.toml", "/Users/me/Library/Logs/blackbird.log")
	decoder := xml.NewDecoder(strings.NewReader(plist))
	decoder.Strict = true
	for {
		if _, err := decoder.Token(); err != nil {
			if err.Error() != "EOF" {
				t.Fatalf("plist isn't XML: %v", err)
			}
			break
		}
	}
	if !strings.Contains(plist, "<string>/Users/me/Library/Application Support/blackbird/config.toml</string>") || !strings.Contains(plist, "<string>local.blackbird</string>") {
		t.Errorf("plist:\n%s", plist)
	}
	if kind, path := serviceFile("darwin", "/Users/me"); kind != "launchd" || path != "/Users/me/Library/LaunchAgents/local.blackbird.plist" {
		t.Errorf("darwin: %s %s", kind, path)
	}
	t.Setenv("XDG_CONFIG_HOME", "")
	if kind, path := serviceFile("linux", "/home/me"); kind != "systemd" || path != "/home/me/.config/systemd/user/blackbird.service" {
		t.Errorf("linux: %s %s", kind, path)
	}
}

// install --no-start writes a unit systemd accepts; uninstall removes it.
func TestServiceInstallWritesAValidUnit(t *testing.T) {
	if runtime.GOOS != "linux" {
		t.Skip("systemd unit")
	}
	home := t.TempDir()
	t.Setenv("HOME", home)
	t.Setenv("XDG_CONFIG_HOME", filepath.Join(home, ".config"))
	t.Setenv("XDG_DATA_HOME", filepath.Join(home, ".local/share"))
	t.Setenv("XDG_STATE_HOME", filepath.Join(home, ".local/state"))
	var out, errs bytes.Buffer
	if err := runService([]string{"install", "--no-start"}, &out, &errs); err == nil {
		t.Error("install without a config should say to run init first")
	}
	if err := runInit([]string{"--downloads", filepath.Join(home, "dl")}, strings.NewReader(""), &out, &errs); err != nil {
		t.Fatal(err)
	}
	if err := runService([]string{"install", "--no-start"}, &out, &errs); err != nil {
		t.Fatalf("%v\n%s", err, errs.String())
	}
	unit := filepath.Join(home, ".config/systemd/user/blackbird.service")
	if _, err := os.Stat(unit); err != nil {
		t.Fatal(err)
	}
	if analyze, err := exec.LookPath("systemd-analyze"); err == nil {
		// systemd-analyze wants the ExecStart binary to exist; it does (the test binary).
		if output, err := exec.Command(analyze, "verify", "--user", unit).CombinedOutput(); err != nil {
			t.Errorf("systemd-analyze verify: %v\n%s", err, output)
		}
	}
	if err := runService([]string{"uninstall", "--no-start"}, &out, &errs); err != nil {
		t.Fatal(err)
	}
	if _, err := os.Stat(unit); err == nil {
		t.Error("uninstall left the unit")
	}
}
