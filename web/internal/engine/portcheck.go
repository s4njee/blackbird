package engine

import (
	"fmt"
	"time"
)

// Port check (plan E32.3): rtorrent can't say whether its listening port is
// reachable, and has no per-torrent count of incoming peers (W-S6). The
// server samples p.is_incoming now and then: an incoming peer in the last
// hour means the port is open; an hour of active torrents without one
// means it is probably closed. An optional external check overrides both.

// Port statuses.
const (
	PortOpen           = "open"
	PortClosed         = "closed"          // an external check said so
	PortProbablyClosed = "probably-closed" // no incoming peer for the window
	PortUnknown        = "unknown"
)

// PortCheck decides the status from observations; its owner serializes calls.
type PortCheck struct {
	// Window is how long without an incoming peer means probably closed (1 hour).
	Window time.Duration
	// ExternalFresh is how long an external answer stands (twice the check interval).
	ExternalFresh time.Duration

	lastIncoming time.Time
	quietSince   time.Time // first sample with active torrents and no incoming peer, since the last one
	external     *externalAnswer
}

type externalAnswer struct {
	open bool
	at   time.Time
	by   string
}

// Observe records one sample: how many active torrents were looked at and
// whether any of their peers had connected to rtorrent.
func (p *PortCheck) Observe(now time.Time, active int, incoming bool) {
	switch {
	case incoming:
		p.lastIncoming, p.quietSince = now, time.Time{}
	case active == 0:
		// No evidence either way; an idle hour isn't a closed port.
		p.quietSince = time.Time{}
	case p.quietSince.IsZero():
		p.quietSince = now
	}
}

// External records an external check's answer; by names the checker.
func (p *PortCheck) External(now time.Time, open bool, by string) {
	p.external = &externalAnswer{open: open, at: now, by: by}
}

// Status is the current status and a sentence saying how it was decided.
func (p *PortCheck) Status(now time.Time) (status, how string) {
	if e := p.external; e != nil && now.Sub(e.at) <= p.ExternalFresh {
		if e.open {
			return PortOpen, fmt.Sprintf("%s reached the port from outside.", e.by)
		}
		return PortClosed, fmt.Sprintf("%s couldn't reach the port from outside.", e.by)
	}
	window := p.Window
	if !p.lastIncoming.IsZero() && now.Sub(p.lastIncoming) <= window {
		return PortOpen, "A peer connected to rtorrent in the last " + span(window) + ", so the port is reachable."
	}
	if !p.quietSince.IsZero() && now.Sub(p.quietSince) >= window {
		return PortProbablyClosed, "No peer has connected to rtorrent in the last " + span(window) + " while torrents were active; the port may not be forwarded."
	}
	if p.quietSince.IsZero() {
		return PortUnknown, "Not enough activity yet: the server looks for incoming peers while torrents are active."
	}
	return PortUnknown, "No incoming peer yet; after " + span(window) + " of activity without one the port counts as probably closed."
}

func span(d time.Duration) string {
	if d >= time.Hour && d%time.Hour == 0 {
		if d == time.Hour {
			return "hour"
		}
		return fmt.Sprintf("%d hours", d/time.Hour)
	}
	return d.Round(time.Second).String()
}
