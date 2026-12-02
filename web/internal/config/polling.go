package config

import (
	"fmt"
	"time"

	"blackbird/web/internal/engine"
)

// minPoll protects the single-threaded daemon from a mistyped interval.
const minPoll = 250 * time.Millisecond

// Polling overrides the engine's tier intervals (ADR-0003). Unset keys keep
// the defaults, several of which scale with the number of torrents.
type Polling struct {
	// Visible: torrents on screen in a browser. Default 1s.
	Visible Duration `toml:"visible"`
	// Active: torrents moving data. Default 1s, 2s above 5,000 torrents.
	Active Duration `toml:"active"`
	// Full: every torrent. Default 5s, then a second per 1,000 torrents from 5,000 (minimum 10s).
	Full Duration `toml:"full"`
	// Static: fields that rarely change (names, sizes). Default 10m.
	Static Duration `toml:"static"`
	// Swarm: seed and peer counts. Default 1m, longer while rtorrent is slow.
	Swarm Duration `toml:"swarm"`
	// Global: totals and rates for the status bar. Default 1s.
	Global Duration `toml:"global"`
	// Detail: the open detail tab. Default 1s.
	Detail Duration `toml:"detail"`
	// IdleActive: Active while no browser is open. Default 5s.
	IdleActive Duration `toml:"idle_active"`
	// IdleFull: Full while no browser is open. Default 30s.
	IdleFull Duration `toml:"idle_full"`
	// IdleGlobal: Global while no browser is open. Default 5s.
	IdleGlobal Duration `toml:"idle_global"`
}

func (p Polling) validate() error {
	for _, field := range p.fields() {
		if *field.value != 0 && field.value.Std() < minPoll {
			return fmt.Errorf("%s must be at least %s", field.name, minPoll)
		}
	}
	return nil
}

func (p *Polling) fields() []struct {
	name  string
	value *Duration
} {
	return []struct {
		name  string
		value *Duration
	}{
		{"visible", &p.Visible}, {"active", &p.Active}, {"full", &p.Full},
		{"static", &p.Static}, {"swarm", &p.Swarm}, {"global", &p.Global},
		{"detail", &p.Detail}, {"idle_active", &p.IdleActive},
		{"idle_full", &p.IdleFull}, {"idle_global", &p.IdleGlobal},
	}
}

// Intervals converts the overrides for engine.Config. Zero keeps a default.
func (p Polling) Intervals() engine.PollIntervals {
	return engine.PollIntervals{
		Visible: p.Visible.Std(), Active: p.Active.Std(), Full: p.Full.Std(),
		Static: p.Static.Std(), Swarm: p.Swarm.Std(), Global: p.Global.Std(),
		Detail: p.Detail.Std(), IdleActive: p.IdleActive.Std(),
		IdleFull: p.IdleFull.Std(), IdleGlobal: p.IdleGlobal.Std(),
	}
}

// Overrides reports the configured intervals using their TOML key names.
func (p Polling) Overrides() map[string]string {
	overrides := make(map[string]string)
	for _, field := range p.fields() {
		if *field.value != 0 {
			overrides[field.name] = field.value.Std().String()
		}
	}
	return overrides
}
