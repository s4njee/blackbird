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
	Visible    Duration `toml:"visible"`
	Active     Duration `toml:"active"`
	Full       Duration `toml:"full"`
	Static     Duration `toml:"static"`
	Swarm      Duration `toml:"swarm"`
	Global     Duration `toml:"global"`
	Detail     Duration `toml:"detail"`
	IdleActive Duration `toml:"idle_active"`
	IdleFull   Duration `toml:"idle_full"`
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
