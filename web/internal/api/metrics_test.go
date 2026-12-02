package api

import (
	"context"
	"net/http"
	"strings"
	"testing"
	"time"

	"github.com/coder/websocket"

	"blackbird/web/internal/engine"
)

func TestMetricsAndReadiness(t *testing.T) {
	h := newHarness(t, 3, nil)
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	conn, _, err := websocket.Dial(ctx, "ws"+strings.TrimPrefix(h.http.URL, "http")+"/api/live", &websocket.DialOptions{
		HTTPHeader: http.Header{"Cookie": {h.cookie.String()}, "Origin": {h.http.URL}},
	})
	if err != nil {
		t.Fatal(err)
	}
	defer conn.CloseNow()
	conn.SetReadLimit(64 << 20)
	conn.Read(ctx) // hello
	conn.Read(ctx) // snapshot

	anonymous := func(edit func(*http.Request)) response {
		return h.do(http.MethodGet, "/metrics", nil, func(r *http.Request) {
			r.Header.Del("Cookie")
			if edit != nil {
				edit(r)
			}
		})
	}
	// The writer counts a frame after sending it; wait for the snapshot's count.
	var local response
	for deadline := time.Now().Add(5 * time.Second); time.Now().Before(deadline); time.Sleep(20 * time.Millisecond) {
		if local = anonymous(nil); strings.Contains(string(local.body), `type="snapshot"`) {
			break
		}
	}
	if local.status != 200 || !strings.HasPrefix(local.header.Get("Content-Type"), "text/plain; version=0.0.4") {
		t.Fatalf("local scrape = %d %v", local.status, local.header)
	}
	for _, want := range []string{
		"blackbird_torrents 3\n", "blackbird_daemon_connected 1\n", "blackbird_live_browsers 1\n",
		`blackbird_live_frames_total{type="snapshot"}`, `blackbird_rpc_tier_polls_total{tier="T1"}`,
		"# TYPE blackbird_rpc_busy_seconds_total counter\n", "blackbird_rpc_busy_ratio ", "process_resident_memory_bytes ",
		`blackbird_poll_interval_seconds{tier="T1"}`, "blackbird_reconnects_total 0\n",
	} {
		if !strings.Contains(string(local.body), want) {
			t.Errorf("metrics lack %q in\n%s", want, local.body)
		}
	}
	// Families are contiguous: each TYPE line appears once.
	if n := strings.Count(string(local.body), "# TYPE blackbird_rpc_tier_polls_total"); n != 1 {
		t.Fatalf("tier polls family split %d times", n)
	}
	proxied := anonymous(func(r *http.Request) { r.Header.Set("X-Forwarded-For", "203.0.113.5") })
	if proxied.status != 401 {
		t.Fatalf("a relayed anonymous scrape = %d", proxied.status)
	}
	remote := h.do(http.MethodGet, "/metrics", nil, func(r *http.Request) { r.Header.Set("X-Forwarded-For", "203.0.113.5") })
	if remote.status != 200 {
		t.Fatalf("a signed-in remote scrape = %d", remote.status)
	}

	if r := h.get("/readyz"); r.status != 200 || string(r.body) != "ready\n" {
		t.Fatalf("readyz = %d %q", r.status, r.body)
	}
	if r := h.get("/healthz"); r.status != 200 {
		t.Fatalf("healthz = %d", r.status)
	}
	unconfigured := newTestServer(t, testConfig(t), Options{})
	ts, _, _ := signedIn(t, unconfigured)
	reply, err := http.Get(ts.URL + "/readyz")
	if err != nil {
		t.Fatal(err)
	}
	reply.Body.Close()
	if reply.StatusCode != 503 {
		t.Fatalf("readyz without a daemon = %d", reply.StatusCode)
	}
}

func TestReconnectCounter(t *testing.T) {
	var o observer
	for _, phase := range []engine.ConnectionPhase{engine.Connecting, engine.Connected, engine.Reconnecting, engine.Reconnecting, engine.Connected, engine.Reconnecting} {
		o.observe(engine.Update{Connection: &engine.ConnectionState{Phase: phase}})
	}
	if got := o.reconnects.Load(); got != 2 {
		t.Fatalf("reconnects = %d", got)
	}
}
