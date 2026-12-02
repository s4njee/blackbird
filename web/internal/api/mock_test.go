package api

import (
	"bufio"
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"io"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strings"
	"sync"
	"testing"
	"time"

	"blackbird/web/internal/auth"
	"blackbird/web/internal/config"
	"blackbird/web/internal/engine"
)

// mockDaemon starts the Rust mock rtorrent (crates/blackbird-testkit) and
// returns its SCGI URL. Set BLACKBIRD_TESTKIT to choose the binary.
func mockDaemon(t *testing.T, torrents int) string {
	t.Helper()
	binary := os.Getenv("BLACKBIRD_TESTKIT")
	if binary == "" {
		root, _ := filepath.Abs("../../..")
		for _, profile := range []string{"release", "debug"} {
			candidate := filepath.Join(root, "target", profile, "blackbird-testkit")
			if _, err := os.Stat(candidate); err == nil {
				binary = candidate
				break
			}
		}
	}
	if binary == "" {
		binary = buildMock(t)
	}
	cmd := exec.Command(binary, "mock", "--torrents", fmt.Sprint(torrents), "--tcp", "127.0.0.1:0", "--unix", filepath.Join(t.TempDir(), "rpc.sock"))
	out, err := cmd.StdoutPipe()
	if err != nil {
		t.Fatal(err)
	}
	cmd.Stderr = cmd.Stdout
	if err := cmd.Start(); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { cmd.Process.Kill(); cmd.Wait() })
	found := make(chan string, 1)
	go func() {
		pattern := regexp.MustCompile(`scgi://127\.0\.0\.1:\d+`)
		scanner := bufio.NewScanner(out)
		for scanner.Scan() {
			if url := pattern.FindString(scanner.Text()); url != "" {
				found <- url
			}
		}
	}()
	select {
	case url := <-found:
		return url
	case <-time.After(15 * time.Second):
		t.Fatal("the mock daemon did not start")
		return ""
	}
}

var buildOnce struct {
	sync.Once
	path string
	err  error
}

// buildMock builds the mock with cargo once per test binary, as the rpc
// package's tests do.
func buildMock(t *testing.T) string {
	t.Helper()
	buildOnce.Do(func() {
		root, _ := filepath.Abs("../../..")
		build := exec.Command("cargo", "build", "--locked", "--bin", "blackbird-testkit")
		build.Dir, build.Stderr = root, os.Stderr
		buildOnce.err = build.Run()
		buildOnce.path = filepath.Join(root, "target", "debug", "blackbird-testkit")
	})
	if buildOnce.err != nil {
		t.Fatalf("build the Rust mock daemon or set BLACKBIRD_TESTKIT: %v", buildOnce.err)
	}
	return buildOnce.path
}

// logBuffer collects server logs for assertions.
type logBuffer struct {
	mu  sync.Mutex
	buf bytes.Buffer
}

func (l *logBuffer) Write(p []byte) (int, error) {
	l.mu.Lock()
	defer l.mu.Unlock()
	return l.buf.Write(p)
}

func (l *logBuffer) String() string {
	l.mu.Lock()
	defer l.mu.Unlock()
	return l.buf.String()
}

// harness is a signed-in client of a Server whose engine follows a mock.
type harness struct {
	t      *testing.T
	server *Server
	http   *httptest.Server
	cookie *http.Cookie
	csrf   string
	logs   *logBuffer
}

func newHarness(t *testing.T, torrents int, mutate func(*config.Config)) *harness {
	t.Helper()
	cfg := testConfig(t)
	cfg.Daemon.URL = mockDaemon(t, torrents)
	cfg.Polling.Full = config.Duration(time.Second)
	if mutate != nil {
		mutate(&cfg)
	}
	logs := &logBuffer{}
	server, err := New(cfg, slog.New(slog.NewTextHandler(logs, nil)), Options{})
	if err != nil {
		t.Fatal(err)
	}
	ctx, cancel := context.WithCancel(context.Background())
	t.Cleanup(cancel)
	go server.daemon.engine.Run(ctx)
	go server.hub.Run(ctx)
	ts, cookie, csrf := signedIn(t, server)
	h := &harness{t: t, server: server, http: ts, cookie: cookie, csrf: csrf, logs: logs}
	h.waitFor(func(s engine.Snapshot) bool {
		return s.Connection.Phase == engine.Connected && len(s.Rows) == torrents
	})
	return h
}

func (h *harness) waitFor(ok func(engine.Snapshot) bool) engine.Snapshot {
	h.t.Helper()
	deadline := time.Now().Add(15 * time.Second)
	for {
		snapshot := h.server.daemon.engine.Snapshot()
		if ok(snapshot) {
			return snapshot
		}
		if time.Now().After(deadline) {
			h.t.Fatalf("timed out; connection %+v with %d rows", snapshot.Connection, len(snapshot.Rows))
		}
		time.Sleep(25 * time.Millisecond)
	}
}

func (h *harness) rows() []engine.Torrent { return h.server.daemon.engine.Snapshot().Rows }

type response struct {
	status int
	header http.Header
	body   []byte
}

func (r response) decode(t *testing.T, value any) {
	t.Helper()
	if err := json.Unmarshal(r.body, value); err != nil {
		t.Fatalf("decode %s: %v", r.body, err)
	}
}

// do sends a request with the session cookie, and for mutations the CSRF
// token. edit may change headers.
func (h *harness) do(method, path string, body io.Reader, edit func(*http.Request)) response {
	h.t.Helper()
	request, err := http.NewRequest(method, h.http.URL+path, body)
	if err != nil {
		h.t.Fatal(err)
	}
	request.AddCookie(h.cookie)
	if method != http.MethodGet {
		request.Header.Set(auth.CSRFHeader, h.csrf)
		request.Header.Set("Content-Type", "application/json")
	}
	if edit != nil {
		edit(request)
	}
	reply, err := http.DefaultClient.Do(request)
	if err != nil {
		h.t.Fatal(err)
	}
	defer reply.Body.Close()
	data, _ := io.ReadAll(reply.Body)
	return response{reply.StatusCode, reply.Header, data}
}

func (h *harness) post(path, body string) response {
	h.t.Helper()
	return h.do(http.MethodPost, path, strings.NewReader(body), nil)
}

func (h *harness) get(path string) response {
	h.t.Helper()
	return h.do(http.MethodGet, path, nil, nil)
}

func jsonDecode(r *http.Response, value any) error {
	return json.NewDecoder(r.Body).Decode(value)
}
