package api

import (
	"bytes"
	"context"
	"fmt"
	"log/slog"
	"net"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"testing"
	"time"

	"blackbird/web/internal/config"
	managed "blackbird/web/internal/daemon"
	"blackbird/web/internal/engine"
	"blackbird/web/protocol"
)

func TestMaxActiveDownloads(t *testing.T) {
	h := newHarness(t, 0, func(c *config.Config) { c.QBittorrent.Enabled = true })
	checkDownloadQueue(t, h, "")
}

type managedHarness struct {
	*harness
	cfg        config.Config
	downloads  string
	ctx        context.Context
	stopEngine context.CancelFunc
	engineDone <-chan struct{}
}

func newManagedHarness(t *testing.T) managedHarness {
	t.Helper()

	binary := os.Getenv("BLACKBIRD_RTORRENT")
	if binary == "" {
		binary = "../../../dist/libexec/blackbird/rtorrent"
	}
	binary, err := filepath.Abs(binary)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := managed.FindBinary(binary); err != nil {
		t.Skipf("stock rTorrent unavailable: %v", err)
	}
	root, err := os.MkdirTemp("", "bbq")
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { os.RemoveAll(root) })
	listener, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	port := listener.Addr().(*net.TCPAddr).Port
	listener.Close()
	rt := managed.Config{Binary: binary, Dir: filepath.Join(root, "rt"), Downloads: filepath.Join(root, "dl"), Port: port}
	ctx, cancel := context.WithCancel(context.Background())
	done := make(chan error, 1)
	supervisor := managed.New(rt, discard())
	go func() { done <- supervisor.Run(ctx) }()
	t.Cleanup(func() {
		cancel()
		if err := <-done; err != nil {
			t.Errorf("rTorrent supervisor: %v", err)
		}
	})
	cfg := testConfig(t)
	cfg.Daemon.URL = rt.URL()
	cfg.QBittorrent.Enabled = true
	cfg.DownloadRoots = []string{rt.Downloads}
	cfg.Polling.IdleFull = config.Duration(time.Second)
	logs := &logBuffer{}
	server, err := New(cfg, slog.New(slog.NewTextHandler(logs, nil)), Options{})
	if err != nil {
		t.Fatal(err)
	}
	engineCtx, stopEngine := context.WithCancel(ctx)
	engineDone := make(chan struct{})
	go func() {
		defer close(engineDone)
		server.daemon.engine.Run(engineCtx)
	}()
	t.Cleanup(stopEngine)
	go server.hub.Run(engineCtx)
	ts, cookie, csrf := signedIn(t, server)
	h := &harness{t: t, server: server, http: ts, cookie: cookie, csrf: csrf, logs: logs}
	h.waitFor(func(s engine.Snapshot) bool { return s.Connection.Phase == engine.Connected })
	return managedHarness{h, cfg, rt.Downloads, ctx, stopEngine, engineDone}
}

// This exercises stock rTorrent's command parser and queue lease.
func TestMaxActiveDownloadsRtorrent(t *testing.T) {
	managed := newManagedHarness(t)
	h := managed.harness
	checkDownloadQueue(t, h, managed.downloads)
	oldOwner := h.server.daemon.engine.QueueState().Owner
	managed.stopEngine()
	<-managed.engineDone
	restarted, err := New(managed.cfg, discard(), Options{})
	if err != nil {
		t.Fatal(err)
	}
	go restarted.daemon.engine.Run(managed.ctx)
	go restarted.hub.Run(managed.ctx)
	h.server = restarted
	h.waitFor(func(s engine.Snapshot) bool {
		return s.Queue.Enforcing && s.Queue.Owner != oldOwner && s.Queue.Config.MaxDownloads == 2 && len(s.Rows) == 5
	})
}

func checkDownloadQueue(t *testing.T, h *harness, downloads string) {
	t.Helper()
	defer func() {
		if t.Failed() {
			for _, row := range h.rows() {
				t.Logf("%s: %s flags=%#x position=%+v %s", row.Name, row.Status, uint16(row.Flags), row.QueuePosition, row.Message)
			}
			t.Log(h.logs.String())
		}
	}()
	if r := h.patch("/api/v1/settings", `{"values":{"rstorrent.queue.enabled":true,"rstorrent.queue.max_downloads":2}}`); r.status != 200 {
		t.Fatalf("settings: %d %s", r.status, r.body)
	}
	lease := h.waitFor(func(s engine.Snapshot) bool { return s.Queue.Enforcing }).Queue
	if !strings.HasPrefix(lease.Owner, "web:") {
		t.Fatalf("unexpected owner: %+v", lease)
	}
	client, err := h.server.daemon.Client(t.Context())
	if err != nil {
		t.Fatal(err)
	}
	until, err := client.Call(t.Context(), "system.time", "")
	if err != nil {
		t.Fatal(err)
	}
	other, err := client.Call(t.Context(), "rstorrent.queue.claim", "", "desktop:test", until.(int64)+30)
	if err != nil || other != int64(0) {
		t.Fatalf("a second owner was not excluded: %v, %v", other, err)
	}
	payload := bytes.Repeat([]byte("blackbird"), 6000)
	add := func(name string, start bool) string {
		t.Helper()
		raw, hash := realTorrent(name, payload)
		got := addResult(t, h.upload(fmt.Sprintf(`{"start":%t}`, start), map[string][]byte{name + ".torrent": raw}))
		if len(got.Accepted) != 1 {
			t.Fatalf("add: %+v", got)
		}
		h.waitTorrent(hash)
		return hash
	}
	assertQueue := func(running, queued []string) {
		t.Helper()
		t.Logf("waiting for %d running and %d queued", len(running), len(queued))
		h.waitFor(func(s engine.Snapshot) bool {
			active := 0
			for _, r := range s.Rows {
				if r.Flags.Has(engine.Started) && !r.Flags.Has(engine.Complete) && !r.Flags.Has(engine.PausedByUs) && !r.Flags.Has(engine.Forced) {
					active++
				}
			}
			if active > 2 {
				t.Fatalf("download cap exceeded: %d", active)
			}
			for _, hash := range running {
				r, ok := h.torrent(hash)
				if !ok || !r.Flags.Has(engine.Started) || r.Flags.Has(engine.PausedByUs) {
					return false
				}
			}
			for _, hash := range queued {
				r, ok := h.torrent(hash)
				if !ok || !r.Flags.Has(engine.Queued) || r.Flags.Has(engine.Started) {
					return false
				}
			}
			return len(running) == active
		})
	}
	state := func(hash string) any {
		t.Helper()
		got, err := client.Call(t.Context(), "d.state", hash)
		if err != nil {
			t.Fatal(err)
		}
		return got
	}
	action := func(action, hash string) {
		t.Helper()
		r := h.post("/api/v1/torrents/actions", fmt.Sprintf(`{"action":%q,"hashes":[%q]}`, action, hash))
		var got protocol.BatchResult
		r.decode(t, &got)
		if r.status != 200 || len(got.OK) != 1 {
			t.Fatalf("%s = %d %+v", action, r.status, got)
		}
	}
	first, second := add("first.bin", true), add("second.bin", true)
	assertQueue([]string{first, second}, nil)
	waiting, manual := add("waiting.bin", true), add("manual.bin", false)
	assertQueue([]string{first, second}, []string{waiting})
	if row, _ := h.torrent(manual); row.Flags.Has(engine.Queued) || state(manual) != int64(0) {
		t.Fatal("add stopped must not put the torrent into the queue")
	}
	var started sync.WaitGroup
	var legacy, native response
	started.Go(func() {
		legacy = h.do("POST", "/api/v2/torrents/start", strings.NewReader("hashes="+manual), func(r *http.Request) {
			r.Header.Set("Content-Type", "application/x-www-form-urlencoded")
		})
	})
	started.Go(func() {
		native = h.post("/api/v1/torrents/actions", fmt.Sprintf(`{"action":"start","hashes":[%q]}`, waiting))
	})
	started.Wait()
	if legacy.status != 200 || native.status != 200 || state(waiting) != int64(0) || state(manual) != int64(0) {
		t.Fatalf("concurrent native and qBittorrent Starts must not bypass the cap: %d %s, %d %s", native.status, native.body, legacy.status, legacy.body)
	}
	assertQueue([]string{first, second}, []string{waiting, manual})
	// Existing positions, not the time of the Start request, determine
	// which waiter runs next. Make the order explicit.
	r := h.post("/api/v1/torrents/actions", fmt.Sprintf(`{"action":"queue_move","queueMove":"bottom","hashes":[%q]}`, manual))
	if r.status != 200 {
		t.Fatalf("reorder: %d %s", r.status, r.body)
	}
	action("pause", first)
	assertQueue([]string{second, waiting}, []string{manual})
	if r, _ := h.torrent(first); !r.Flags.Has(engine.PausedByUs) || r.Flags.Has(engine.Queued) {
		t.Fatalf("queue should not resume a manual pause: %+v", r)
	}
	action("stop", second)
	assertQueue([]string{waiting, manual}, nil)
	if downloads != "" {
		magnet := strings.Repeat("B7", 20)
		uri := "magnet:?xt=urn:btih:" + magnet + "&tr=http%3A%2F%2F127.0.0.1%3A9%2Fannounce"
		if got := addResult(t, h.post("/api/v1/torrents", fmt.Sprintf(`{"uris":[%q]}`, uri))); len(got.Accepted) != 1 {
			t.Fatalf("add magnet: %+v", got)
		}
		assertQueue([]string{waiting, manual}, []string{magnet})
		if state(magnet) != int64(0) {
			t.Fatal("a waiting magnet must not start metadata acquisition")
		}
		removed := batch(t, h.post("/api/v1/torrents/remove", fmt.Sprintf(`{"hashes":[%q],"withData":false}`, magnet)))
		if len(removed.OK) != 1 {
			t.Fatalf("remove magnet: %+v", removed)
		}
		next := add("next.bin", true)
		assertQueue([]string{waiting, manual}, []string{next})
		// Supply the payload on disk and verify completion releases the
		// slot while the now-complete torrent stays started to seed.
		if err := os.WriteFile(filepath.Join(downloads, "waiting.bin"), payload, 0o644); err != nil {
			t.Fatal(err)
		}
		action("recheck", waiting)
		assertQueue([]string{manual, next}, nil)
		if finished, _ := h.torrent(waiting); !finished.Flags.Has(engine.Complete | engine.Started) {
			t.Fatalf("the finished download should still be seeding: %+v", finished)
		}
	}
}
