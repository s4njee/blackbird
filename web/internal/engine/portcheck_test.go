package engine

import (
	"strings"
	"testing"
	"time"
)

func TestPortCheckVerdicts(t *testing.T) {
	now := time.Unix(1_800_000_000, 0)
	p := &PortCheck{Window: time.Hour, ExternalFresh: 10 * time.Minute}
	status := func() string { s, _ := p.Status(now); return s }
	if status() != PortUnknown {
		t.Fatal("nothing observed yet")
	}
	// Idle torrents are no evidence.
	p.Observe(now, 0, false)
	now = now.Add(2 * time.Hour)
	if status() != PortUnknown {
		t.Fatal("idle is not closed")
	}
	// Active without incoming peers: unknown, then probably closed after the window.
	p.Observe(now, 5, false)
	now = now.Add(59 * time.Minute)
	p.Observe(now, 5, false)
	if s, how := p.Status(now); s != PortUnknown || !strings.Contains(how, "after hour of activity") {
		t.Fatalf("within the window: %s %q", s, how)
	}
	now = now.Add(time.Minute)
	if s, how := p.Status(now); s != PortProbablyClosed || !strings.Contains(how, "may not be forwarded") {
		t.Fatalf("after the window: %s %q", s, how)
	}
	// One incoming peer: open for the next hour.
	p.Observe(now, 5, true)
	if s, how := p.Status(now); s != PortOpen || !strings.Contains(how, "in the last hour") {
		t.Fatalf("incoming: %s %q", s, how)
	}
	now = now.Add(61 * time.Minute)
	if status() != PortUnknown {
		t.Fatalf("an old incoming peer: %s", status())
	}
	// An external answer wins while fresh.
	p.Observe(now, 5, true)
	p.External(now, false, "check.example")
	if s, how := p.Status(now); s != PortClosed || how != "check.example couldn't reach the port from outside." {
		t.Fatalf("external: %s %q", s, how)
	}
	now = now.Add(11 * time.Minute)
	if status() != PortOpen {
		t.Fatalf("stale external answer: %s", status())
	}
}
