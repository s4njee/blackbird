package daemon

import (
	"bytes"
	"context"
	"crypto/sha1"
	"fmt"
	"io"
	"log/slog"
	"net"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"sync"
	"syscall"
	"testing"
	"time"

	"blackbird/web/internal/rpc"
)

func TestRCHasWhatTheSpecsExpect(t *testing.T) {
	c := Config{Dir: "/state/blackbird/rtorrent", Downloads: "/home/me/My Downloads", Port: 51413, DHT: true, PEX: false}
	rc := c.RC()
	for _, want := range []string{
		"session.path.set = /state/blackbird/rtorrent/session",
		`directory.default.set = "/home/me/My Downloads"`,
		"network.scgi.open_local = /state/blackbird/rtorrent/rpc.socket",
		"network.port_range.set = 51413-51413",
		"network.port_random.set = no",
		"dht.mode.set = on",
		`schedule2 = dht_bootstrap_1, 10, 3600, "dht.add_node = router.bittorrent.com:6881"`,
		"protocol.pex.set = no",
		"try_import = /state/blackbird/rtorrent/settings.rc",
		"try_import = /state/blackbird/rtorrent/custom.rc",
	} {
		if !strings.Contains(rc, want+"\n") {
			t.Errorf("rc lacks %q:\n%s", want, rc)
		}
	}
	if strings.Contains(rc, "bind_address") {
		t.Error("only IPv4Only binds an address")
	}
	c.IPv4Only = true
	if !strings.Contains(c.RC(), "\nnetwork.bind_address.set = 0.0.0.0\n") {
		t.Errorf("IPv4Only doesn't bind 0.0.0.0:\n%s", c.RC())
	}
	if strings.Index(rc, "try_import = /state/blackbird/rtorrent/settings.rc") > strings.Index(rc, "try_import = /state/blackbird/rtorrent/custom.rc") {
		t.Error("custom.rc must be imported last, so the user's settings win")
	}
}

func TestFindBinary(t *testing.T) {
	if _, err := FindBinary("/nonexistent/rtorrent"); err == nil {
		t.Error("a configured binary that doesn't exist must be an error")
	}
	t.Setenv("PATH", t.TempDir())
	if _, err := FindBinary(""); err == nil || !strings.Contains(err.Error(), "[daemon] url") {
		t.Errorf("no rtorrent anywhere: %v", err)
	}
}

// binary is the rtorrent the integration tests run: BLACKBIRD_RTORRENT, the
// one `make` builds into dist/, or rtorrent on PATH.
func binary(t *testing.T) string {
	t.Helper()
	candidates := []string{os.Getenv("BLACKBIRD_RTORRENT"), "../../../dist/libexec/blackbird/rtorrent"}
	for _, c := range candidates {
		if c == "" {
			continue
		}
		if path, err := filepath.Abs(c); err == nil {
			if _, err := os.Stat(path); err == nil {
				return path
			}
		}
	}
	if path, err := exec.LookPath("rtorrent"); err == nil && strings.HasPrefix(Version(path), "0.15") {
		return path
	}
	t.Skip("no rtorrent 0.15: run `make rtorrent` or set BLACKBIRD_RTORRENT")
	return ""
}

func shortDir(t *testing.T) string {
	t.Helper()
	// Unix socket paths are short; t.TempDir() can be too long on macOS.
	dir, err := os.MkdirTemp("", "bb")
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { os.RemoveAll(dir) })
	return dir
}

func fastTimings(t *testing.T) {
	old := []time.Duration{firstBackoff, maxBackoff, stopTimeout}
	firstBackoff, maxBackoff, stopTimeout = 100*time.Millisecond, 200*time.Millisecond, 20*time.Second
	t.Cleanup(func() { firstBackoff, maxBackoff, stopTimeout = old[0], old[1], old[2] })
}

// call makes one XML-RPC call to the managed rtorrent.
func call(t *testing.T, c Config, method string, args ...any) (any, error) {
	t.Helper()
	endpoint, err := rpc.ParseEndpoint(c.URL())
	if err != nil {
		t.Fatal(err)
	}
	transport, err := rpc.NewTransport(endpoint, rpc.TransportOptions{})
	if err != nil {
		t.Fatal(err)
	}
	defer transport.CloseIdleConnections()
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	client, err := rpc.Connect(ctx, transport, rpc.XML, slog.New(slog.NewTextHandler(io.Discard, nil)))
	if err != nil {
		return nil, err
	}
	return client.Call(ctx, method, args...)
}

func waitFor(t *testing.T, what string, ok func() bool) {
	t.Helper()
	deadline := time.Now().Add(20 * time.Second)
	for time.Now().Before(deadline) {
		if ok() {
			return
		}
		time.Sleep(100 * time.Millisecond)
	}
	t.Fatalf("timed out waiting for %s", what)
}

// torrent is a one-file .torrent for data, bencoded by hand. It names a
// tracker: with DHT off rtorrent drops a torrent that has none.
func torrent(name string, data []byte) []byte {
	const piece = 16384
	var pieces bytes.Buffer
	for i := 0; i < len(data); i += piece {
		sum := sha1.Sum(data[i:min(i+piece, len(data))])
		pieces.Write(sum[:])
	}
	info := fmt.Sprintf("d6:lengthi%de4:name%d:%s12:piece lengthi%de6:pieces%d:%se",
		len(data), len(name), name, piece, pieces.Len(), pieces.String())
	const announce = "http://127.0.0.1:9/announce"
	return []byte(fmt.Sprintf("d8:announce%d:%s4:info%se", len(announce), announce, info))
}

// The supervisor's whole life against the real rtorrent: start, a torrent
// added, a crash and restart with the torrent kept, then a clean stop that
// leaves the session and no lock behind, and a second start that finds it.
func TestSupervisorKeepsRtorrentRunning(t *testing.T) {
	fastTimings(t)
	dir := shortDir(t)
	c := Config{Binary: binary(t), Dir: filepath.Join(dir, "rt"), Downloads: filepath.Join(dir, "dl"), Port: 52413, DHT: false, PEX: false}
	logs := &syncBuffer{}
	s := New(c, slog.New(slog.NewTextHandler(logs, nil)))

	ctx, cancel := context.WithCancel(context.Background())
	done := make(chan error, 1)
	go func() { done <- s.Run(ctx) }()
	alive := func() bool { _, err := call(t, c, "system.client_version"); return err == nil }
	waitFor(t, "rtorrent to answer", alive)

	info, err := os.Stat(c.Dir)
	if err != nil || info.Mode().Perm() != 0o700 {
		t.Errorf("state folder mode = %v, %v", info.Mode().Perm(), err)
	}
	if v, _ := call(t, c, "network.port_range"); fmt.Sprint(v) != "52413-52413" {
		t.Errorf("port range = %v", v)
	}

	data := bytes.Repeat([]byte("blackbird"), 5000)
	if err := os.WriteFile(filepath.Join(c.Downloads, "sample.bin"), data, 0o644); err != nil {
		t.Fatal(err)
	}
	if _, err := call(t, c, "load.raw_start", "", torrent("sample.bin", data)); err != nil {
		t.Fatal(err)
	}
	count := func() int {
		v, err := call(t, c, "download_list", "")
		if err != nil {
			return -1
		}
		list, _ := v.([]any)
		return len(list)
	}
	waitFor(t, "the torrent to be listed", func() bool { return count() == 1 })

	// A crash: rtorrent is killed and comes back with its session.
	first := s.PID()
	if err := syscall.Kill(first, syscall.SIGKILL); err != nil {
		t.Fatal(err)
	}
	waitFor(t, "a restarted rtorrent", func() bool { return s.Restarts() == 1 && s.PID() != 0 && s.PID() != first && alive() })
	waitFor(t, "the torrent after the restart", func() bool { return count() == 1 })
	if !strings.Contains(logs.String(), "rtorrent exited; restarting") {
		t.Errorf("no restart logged:\n%s", logs)
	}

	// A clean stop.
	cancel()
	select {
	case err := <-done:
		if err != nil {
			t.Fatal(err)
		}
	case <-time.After(30 * time.Second):
		t.Fatal("Run didn't return after the context ended")
	}
	if _, err := os.Stat(filepath.Join(c.Dir, "session", "rtorrent.lock")); err == nil {
		t.Error("a clean stop left the session lock")
	}
	sessions, _ := filepath.Glob(filepath.Join(c.Dir, "session", "*.torrent"))
	if len(sessions) != 1 {
		t.Errorf("session holds %d torrents", len(sessions))
	}

	// Started again, it finds the torrent.
	ctx, cancel = context.WithCancel(context.Background())
	defer cancel()
	go func() { done <- s.Run(ctx) }()
	waitFor(t, "the torrent after a clean restart", func() bool { return count() == 1 })
	cancel()
	<-done
}

// An rtorrent left running by a Blackbird that was killed is asked to stop
// before a new one starts on the same session.
func TestOrphanIsStopped(t *testing.T) {
	fastTimings(t)
	dir := shortDir(t)
	c := Config{Binary: binary(t), Dir: filepath.Join(dir, "rt"), Downloads: filepath.Join(dir, "dl"), Port: 52414}
	if err := c.Prepare(); err != nil {
		t.Fatal(err)
	}
	orphan := exec.Command(c.Binary, "-n", "-o", "import="+filepath.Join(c.Dir, rcFile))
	orphan.Env = append(os.Environ(), "HOME="+c.Dir)
	orphan.Stdout, orphan.Stderr = io.Discard, io.Discard
	if err := orphan.Start(); err != nil {
		t.Fatal(err)
	}
	exited := make(chan struct{})
	go func() { orphan.Wait(); close(exited) }()
	t.Cleanup(func() { orphan.Process.Kill() })
	waitFor(t, "the orphan to answer", func() bool { _, err := call(t, c, "system.client_version"); return err == nil })

	logs := &syncBuffer{}
	s := New(c, slog.New(slog.NewTextHandler(logs, nil)))
	ctx, cancel := context.WithCancel(context.Background())
	done := make(chan error, 1)
	go func() { done <- s.Run(ctx) }()
	select {
	case <-exited:
	case <-time.After(25 * time.Second):
		t.Fatal("the orphan wasn't stopped")
	}
	waitFor(t, "the new rtorrent", func() bool { _, err := call(t, c, "system.client_version"); return err == nil && s.PID() != 0 })
	if !strings.Contains(logs.String(), "still running; asking it to stop") {
		t.Errorf("orphan not logged:\n%s", logs)
	}
	cancel()
	if err := <-done; err != nil {
		t.Fatal(err)
	}
}

// syncBuffer is a log destination the test can read while the supervisor writes.
type syncBuffer struct {
	mu  sync.Mutex
	buf bytes.Buffer
}

func (b *syncBuffer) Write(p []byte) (int, error) {
	b.mu.Lock()
	defer b.mu.Unlock()
	return b.buf.Write(p)
}

func (b *syncBuffer) String() string {
	b.mu.Lock()
	defer b.mu.Unlock()
	return b.buf.String()
}

// The generated rc is shared with the desktop app, which writes the same text
// (crates/blackbird-core/src/managed.rs). BLACKBIRD_UPDATE_GOLDEN=1 rewrites it.
func TestRCGolden(t *testing.T) {
	c := Config{Dir: "/STATE/blackbird/rtorrent", Downloads: "/HOME/My Downloads", Port: 51413, DHT: true, PEX: false}
	golden := filepath.Join("..", "..", "..", "docs", "spec", "managed-rtorrent.rc")
	if os.Getenv("BLACKBIRD_UPDATE_GOLDEN") != "" {
		if err := os.WriteFile(golden, []byte(c.RC()), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	want, err := os.ReadFile(golden)
	if err != nil {
		t.Fatal(err)
	}
	if c.RC() != string(want) {
		t.Errorf("rc differs from %s; regenerate with BLACKBIRD_UPDATE_GOLDEN=1 and update the Rust side:\n%s", golden, c.RC())
	}
}

// A taken peer port is seen as taken, and a free one found instead (backlog-prod U2.4).
func TestPorts(t *testing.T) {
	held, err := net.Listen("tcp4", ":0")
	if err != nil {
		t.Fatal(err)
	}
	defer held.Close()
	port := held.Addr().(*net.TCPAddr).Port
	if PortFree(port) {
		t.Errorf("port %d is held but looks free", port)
	}
	free, err := FreePort()
	if err != nil {
		t.Fatal(err)
	}
	if free == port || !PortFree(free) {
		t.Errorf("FreePort gave %d", free)
	}
}
