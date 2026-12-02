package api

import (
	"context"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"rstorrent/web/internal/config"
	"rstorrent/web/internal/engine"
)

func TestPortCheckFromIncomingPeers(t *testing.T) {
	h := newHarness(t, 40, nil)
	h.waitFor(func(s engine.Snapshot) bool {
		for _, r := range s.Rows {
			if r.Flags.Has(engine.Started) && r.Flags.Has(engine.Open) && r.Peers+r.Seeds > 0 {
				return true
			}
		}
		return false
	})
	client, err := h.server.daemon.Client(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	force := func(v int64) {
		if _, err := client.Call(context.Background(), "mock.incoming.set", "", v); err != nil {
			t.Fatal(err)
		}
	}
	now := time.Now()
	check := &engine.PortCheck{Window: time.Hour, ExternalFresh: 10 * time.Minute}

	// No incoming peers for an hour of activity: probably closed.
	force(0)
	if got, _ := h.server.portTick(context.Background(), check, now); got.Status != engine.PortUnknown {
		t.Fatalf("first sample %+v", got)
	}
	got, _ := h.server.portTick(context.Background(), check, now.Add(time.Hour))
	if got.Status != engine.PortProbablyClosed {
		t.Fatalf("an hour later %+v", got)
	}
	// Incoming peers: open.
	force(1)
	got, _ = h.server.portTick(context.Background(), check, now.Add(time.Hour+time.Minute))
	if got.Status != engine.PortOpen {
		t.Fatalf("with incoming peers %+v", got)
	}
}

func TestPortCheckAsksTheExternalChecker(t *testing.T) {
	answer := `{"open": false}`
	var asked string
	checker := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		asked = r.URL.Query().Get("port")
		w.Write([]byte(answer))
	}))
	defer checker.Close()
	h := newHarness(t, 1, func(c *config.Config) { c.PortCheck.ExternalURL = checker.URL + "/?port={port}" })
	check := &engine.PortCheck{Window: time.Hour, ExternalFresh: 10 * time.Minute}
	got, ok := h.server.portTick(context.Background(), check, time.Now())
	if !ok || got.Status != engine.PortClosed || asked != "51413" || !strings.Contains(got.How, "127.0.0.1") {
		t.Fatalf("closed: %+v asked %q", got, asked)
	}
	answer = "Port 51413 is open."
	if got, _ = h.server.portTick(context.Background(), check, time.Now()); got.Status != engine.PortOpen {
		t.Fatalf("text answer: %+v", got)
	}
	answer = "no idea"
	if got, _ = h.server.portTick(context.Background(), check, time.Now().Add(30*time.Minute)); got.Status == engine.PortOpen && strings.Contains(got.How, "outside") {
		t.Fatalf("an unusable answer must not count: %+v", got)
	}
}
