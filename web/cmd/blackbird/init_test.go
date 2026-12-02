package main

import (
	"bytes"
	"context"
	"net"
	"net/http"
	"net/http/cookiejar"
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"strings"
	"testing"
	"time"
)

// rtorrentForTest is an rtorrent 0.15 to manage: BLACKBIRD_RTORRENT, the one
// `make` builds, or rtorrent on PATH.
func rtorrentForTest(t *testing.T) string {
	t.Helper()
	for _, candidate := range []string{os.Getenv("BLACKBIRD_RTORRENT"), "../../../dist/libexec/blackbird/rtorrent"} {
		if candidate == "" {
			continue
		}
		if path, err := filepath.Abs(candidate); err == nil {
			if _, err := os.Stat(path); err == nil {
				return path
			}
		}
	}
	if path, err := exec.LookPath("rtorrent"); err == nil {
		return path
	}
	t.Skip("no rtorrent: run `make rtorrent` or set BLACKBIRD_RTORRENT")
	return ""
}

func freePort(t *testing.T) int {
	t.Helper()
	l, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	defer l.Close()
	return l.Addr().(*net.TCPAddr).Port
}

// From an empty home folder to a signed-in console (plan E35.2): init writes
// the config and the first user, serve starts the managed rtorrent, and the
// user signs in and finds rtorrent connected.
func TestInitThenServe(t *testing.T) {
	binary := rtorrentForTest(t)
	home, err := os.MkdirTemp("", "bbhome") // short: the rtorrent socket lives below it
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { os.RemoveAll(home) })
	for name, value := range map[string]string{
		"HOME": home, "XDG_CONFIG_HOME": filepath.Join(home, ".config"),
		"XDG_STATE_HOME": filepath.Join(home, ".local/state"), "XDG_DATA_HOME": filepath.Join(home, ".local/share"),
	} {
		t.Setenv(name, value)
	}
	for _, name := range []string{"BLACKBIRD_LISTEN", "BLACKBIRD_DAEMON_URL", "BLACKBIRD_BASE_PATH"} {
		t.Setenv(name, "")
		os.Unsetenv(name)
	}
	listen := "127.0.0.1:" + itoa(freePort(t))
	peerPort := freePort(t)

	var out, errs bytes.Buffer
	stdin := strings.NewReader("correct horse battery\n")
	if err := runInit([]string{"--downloads", "~/Torrents", "--port", itoa(peerPort), "--listen", listen, "--user", "alice", "--password-stdin"}, stdin, &out, &errs); err != nil {
		t.Fatalf("init: %v\n%s", err, errs.String())
	}
	if !strings.Contains(out.String(), "Added user alice") || !strings.Contains(out.String(), "http://"+listen) {
		t.Errorf("init said:\n%s", out.String())
	}
	path := filepath.Join(home, ".config/blackbird/config.toml")
	text, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(text), `downloads = "`+filepath.Join(home, "Torrents")+`"`) {
		t.Errorf("config.toml:\n%s", text)
	}
	if err := runInit(nil, strings.NewReader(""), &out, &errs); err == nil || !strings.Contains(err.Error(), "already exists") {
		t.Errorf("a second init: %v", err)
	}
	// Use the rtorrent under test.
	if err := os.WriteFile(path, append(text, []byte("binary = \""+binary+"\"\n")...), 0o600); err != nil {
		t.Fatal(err)
	}

	ctx, cancel := context.WithCancel(context.Background())
	served := make(chan error, 1)
	var serveLog bytes.Buffer
	go func() { served <- run(ctx, []string{"serve"}, &bytes.Buffer{}, &serveLog) }()
	defer func() {
		cancel()
		select {
		case err := <-served:
			if err != nil {
				t.Errorf("serve: %v", err)
			}
		case <-time.After(30 * time.Second):
			t.Error("serve didn't stop")
		}
	}()

	base := "http://" + listen
	jar, _ := cookiejar.New(nil)
	client := &http.Client{Jar: jar, Timeout: 5 * time.Second}
	ready := func() bool {
		resp, err := client.Get(base + "/readyz")
		if err != nil {
			return false
		}
		resp.Body.Close()
		return resp.StatusCode == 200
	}
	deadline := time.Now().Add(30 * time.Second)
	for !ready() {
		if time.Now().After(deadline) {
			t.Fatalf("the console never saw rtorrent connected; serve log:\n%s", serveLog.String())
		}
		time.Sleep(200 * time.Millisecond)
	}
	request, _ := http.NewRequest("POST", base+"/api/v1/session", strings.NewReader(`{"username":"alice","password":"correct horse battery"}`))
	request.Header.Set("Content-Type", "application/json")
	request.Header.Set("Origin", base)
	resp, err := client.Do(request)
	if err != nil {
		t.Fatal(err)
	}
	resp.Body.Close()
	if resp.StatusCode != 200 {
		t.Fatalf("sign-in = %d", resp.StatusCode)
	}
	resp, err = client.Get(base + "/api/v1/session")
	if err != nil {
		t.Fatal(err)
	}
	resp.Body.Close()
	if resp.StatusCode != 200 {
		t.Errorf("session after sign-in = %d", resp.StatusCode)
	}
	if _, err := os.Stat(filepath.Join(home, "Torrents")); err != nil {
		t.Errorf("downloads folder: %v", err)
	}
}

func itoa(n int) string { return strconv.Itoa(n) }

// A rejected password leaves nothing behind, so init can run again.
func TestInitRejectedPasswordWritesNothing(t *testing.T) {
	home := t.TempDir()
	t.Setenv("HOME", home)
	t.Setenv("XDG_CONFIG_HOME", filepath.Join(home, "c"))
	t.Setenv("XDG_DATA_HOME", filepath.Join(home, "d"))
	t.Setenv("XDG_STATE_HOME", filepath.Join(home, "s"))
	var out, errs bytes.Buffer
	err := runInit([]string{"--user", "bob", "--password-stdin"}, strings.NewReader("short\n"), &out, &errs)
	if err == nil {
		t.Fatal("a 5-character password was accepted")
	}
	if _, err := os.Stat(filepath.Join(home, "c/blackbird/config.toml")); err == nil {
		t.Error("config.toml was left behind")
	}
	if err := runInit([]string{"--user", "bob", "--password-stdin"}, strings.NewReader("long enough now\n"), &out, &errs); err != nil {
		t.Errorf("second try: %v", err)
	}
}
