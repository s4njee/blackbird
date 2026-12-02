package automation

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"math"
	"strings"
	"sync"
	"time"

	"rstorrent/web/internal/engine"
	"rstorrent/web/protocol"
)

// Share limits (plan E31.1, docs/spec/share-limits.md).

// Limit actions.
const (
	LimitStop       = "stop"
	LimitRemove     = "remove"
	LimitRemoveData = "remove_data"
)

const (
	maxRatio   = 1000
	maxMinutes = 5_256_000 // ten years
	noLimit    = -1
)

// ValidLimits checks one level. -1 means no limit; a field may be missing.
func ValidLimits(l protocol.ShareLimits) error {
	if r := l.Ratio; r != nil && *r != noLimit && (math.IsNaN(*r) || *r < 0.01 || *r > maxRatio) {
		return fmt.Errorf("ratio must be from 0.01 to %d, or -1 for no limit", maxRatio)
	}
	for name, m := range map[string]*int64{"seedingMinutes": l.SeedingMinutes, "inactiveMinutes": l.InactiveMinutes} {
		if m != nil && *m != noLimit && (*m < 1 || *m > maxMinutes) {
			return fmt.Errorf("%s must be from 1 to %d, or -1 for no limit", name, maxMinutes)
		}
	}
	if a := l.Action; a != nil && *a != LimitStop && *a != LimitRemove && *a != LimitRemoveData {
		return errors.New("action must be stop, remove or remove_data")
	}
	return nil
}

// ParseLimits reads d.custom=rstorrent.limits leniently: unknown fields
// are ignored and a field that breaks the rules counts as missing.
func ParseLimits(text string) protocol.ShareLimits {
	var l protocol.ShareLimits
	if strings.TrimSpace(text) == "" || json.Unmarshal([]byte(text), &l) != nil {
		return protocol.ShareLimits{}
	}
	if ValidLimits(protocol.ShareLimits{Ratio: l.Ratio}) != nil {
		l.Ratio = nil
	}
	if ValidLimits(protocol.ShareLimits{SeedingMinutes: l.SeedingMinutes}) != nil {
		l.SeedingMinutes = nil
	}
	if ValidLimits(protocol.ShareLimits{InactiveMinutes: l.InactiveMinutes}) != nil {
		l.InactiveMinutes = nil
	}
	if ValidLimits(protocol.ShareLimits{Action: l.Action}) != nil {
		l.Action = nil
	}
	return l
}

// EncodeLimits is the stored form: "" when nothing is set.
func EncodeLimits(l protocol.ShareLimits) string {
	if l == (protocol.ShareLimits{}) {
		return ""
	}
	data, _ := json.Marshal(l)
	return string(data)
}

// LimitSettings are the label and global levels the server keeps. The
// global ratio isn't here: it is rtorrent's ratio group.
type LimitSettings struct {
	Global                protocol.ShareLimits            `json:"global"`
	Labels                map[string]protocol.ShareLimits `json:"labels,omitempty"`
	MinimumSeedingMinutes int64                           `json:"minimumSeedingMinutes,omitempty"`
}

// RatioGroup is rtorrent's seeding ratio group (docs/spec/automation.md).
type RatioGroup struct {
	Enabled     bool
	MinPercent  int64
	MaxPercent  int64
	UploadBytes int64
}

// Reached applies the group's rule to one torrent.
func (g RatioGroup) Reached(uploaded, done uint64) bool {
	up, total := int64(uploaded), int64(done)
	return up >= g.UploadBytes && up*100 >= total*g.MinPercent || g.MaxPercent > 0 && up*100 > total*g.MaxPercent
}

// ShareLimits is the rule. Use it by pointer: it keeps each torrent's last
// activity in memory. That record isn't persisted: after a restart,
// inactivity counts from the restart (W-S6), and persisting it would rewrite
// megabytes of state every few seconds at 50k torrents.
type ShareLimits struct {
	// Settings returns the server's levels.
	Settings func() LimitSettings
	// Group reads rtorrent's ratio group; an error leaves the global ratio unknown for this round.
	Group func(ctx context.Context) (RatioGroup, error)
	// RemoveData removes one torrent and its data, as the console's Remove + data does.
	RemoveData func(ctx context.Context, hash string) error

	mu     sync.Mutex
	active map[string]int64 // last second each seeding torrent moved data
}

func (*ShareLimits) Name() string { return "share-limits" }

// heldKey marks, in the rule's memory, a torrent the server took over from
// rtorrent's ratio group.
const heldKey = "held/"

// level is one resolved field and where it came from.
type level[T any] struct {
	value T
	from  string // "torrent", `label "tv"` or "global"; "" when no level sets it
}

func pick[T any](torrent, label, global *T, labelName string) level[T] {
	switch {
	case torrent != nil:
		return level[T]{*torrent, "torrent"}
	case label != nil:
		return level[T]{*label, fmt.Sprintf("label %q", labelName)}
	case global != nil:
		return level[T]{*global, "global"}
	}
	return level[T]{}
}

func (r *ShareLimits) Evaluate(ctx context.Context, in Input) ([]Action, error) {
	r.mu.Lock()
	defer r.mu.Unlock()
	if r.active == nil {
		r.active = map[string]int64{}
	}
	settings := r.Settings()
	group, err := RatioGroup{}, error(nil)
	if r.Group != nil {
		group, err = r.Group(ctx)
	}
	groupKnown := err == nil
	now := in.Now.Unix()
	seen := map[string]bool{}
	var actions []Action
	for _, row := range in.Snapshot.Rows {
		seeding := row.Flags.Has(engine.Started) && row.Flags.Has(engine.HasStatic) && row.Size > 0 && row.Completed >= row.Size
		if !seeding {
			continue
		}
		seen[row.Hash] = true
		// Inactivity: the server's own record; unknown counts as active now.
		active, known := r.active[row.Hash]
		if !known || row.DownRate+row.UpRate > 0 {
			active = now
			r.active[row.Hash] = now
		}

		torrent := ParseLimits(row.Limits)
		label := settings.Labels[row.Label]
		global := settings.Global
		ratio := pick(torrent.Ratio, label.Ratio, nil, row.Label)
		seedingLimit := pick(torrent.SeedingMinutes, label.SeedingMinutes, global.SeedingMinutes, row.Label)
		inactiveLimit := pick(torrent.InactiveMinutes, label.InactiveMinutes, global.InactiveMinutes, row.Label)
		action := pick(torrent.Action, label.Action, global.Action, row.Label)
		if action.from == "" {
			action = level[string]{LimitStop, "global"}
		}
		finished := row.FinishedAt
		if finished <= 0 {
			finished = row.AddedAt
		}
		seeded := now - finished
		guarded := settings.MinimumSeedingMinutes > 0 && seeded < settings.MinimumSeedingMinutes*60

		// Take the torrent over from rtorrent's group when the group would do the wrong thing.
		held := in.Memory.Has(heldKey + row.Hash)
		if groupKnown && group.Enabled && !held && (ratio.from != "" || action.value != LimitStop || guarded) {
			var why string
			switch {
			case ratio.from != "":
				why = "its ratio limit comes from the " + ratio.from
			case action.value != LimitStop:
				why = "its action is " + action.value
			default:
				why = "it hasn't seeded for the minimum time yet"
			}
			held = true
			in.Memory.Set(heldKey+row.Hash, true)
			actions = append(actions, Action{
				Key: "hold:" + row.Hash, Hashes: []string{row.Hash},
				Command: &engine.Command{Action: engine.HoldFromRatioGroup},
				Reason:  "Share limits: the server enforces this torrent's limits from now on, because " + why + ", so rtorrent's ratio group skips it.",
			})
		}
		if guarded {
			continue
		}

		// The first limit reached acts.
		var reached, kind, value, from string
		switch {
		case ratio.from != "" && ratio.value != noLimit && float64(row.UpTotal) >= ratio.value*float64(row.Completed):
			kind, value, from = "ratio", fmt.Sprintf("%.2f", ratio.value), ratio.from
			reached = fmt.Sprintf("ratio %.2f ≥ %.2f (%s)", float64(row.UpTotal)/float64(row.Completed), ratio.value, from)
		case ratio.from == "" && held && groupKnown && group.Enabled && group.Reached(row.UpTotal, row.Completed):
			kind, value, from = "ratio", fmt.Sprintf("%d/%d/%d", group.MinPercent, group.UploadBytes, group.MaxPercent), "global"
			reached = fmt.Sprintf("ratio %.2f, rtorrent's ratio group (global)", float64(row.UpTotal)/float64(row.Completed))
		case seedingLimit.from != "" && seedingLimit.value != noLimit && seeded >= seedingLimit.value*60:
			kind, value, from = "seeding", fmt.Sprint(seedingLimit.value), seedingLimit.from
			reached = fmt.Sprintf("seeded for %s ≥ %s (%s)", minutes(seeded/60), minutes(seedingLimit.value), from)
		case inactiveLimit.from != "" && inactiveLimit.value != noLimit && now-active >= inactiveLimit.value*60:
			kind, value, from = "inactive", fmt.Sprint(inactiveLimit.value), inactiveLimit.from
			reached = fmt.Sprintf("inactive for %s ≥ %s (%s)", minutes((now-active)/60), minutes(inactiveLimit.value), from)
		default:
			continue
		}
		key := fmt.Sprintf("%s:%s:%s=%s:%d", action.value, row.Hash, kind, value, finished)
		a := Action{Key: key, Hashes: []string{row.Hash}}
		switch action.value {
		case LimitStop:
			a.Command, a.Reason = &engine.Command{Action: engine.Stop}, "Share limit reached: "+reached+"; stopped."
		case LimitRemove:
			a.Command, a.Reason = &engine.Command{Action: engine.Remove}, "Share limit reached: "+reached+"; removed, data kept."
		case LimitRemoveData:
			hash := row.Hash
			a.Effect = func(ctx context.Context) error {
				if r.RemoveData == nil {
					return errors.New("removing data isn't available")
				}
				return r.RemoveData(ctx, hash)
			}
			a.Reason = "Share limit reached: " + reached + "; removed with its data."
		}
		actions = append(actions, a)
	}
	// Forget activity of torrents no longer seeding, and takeovers of torrents that are gone.
	for hash := range r.active {
		if !seen[hash] {
			delete(r.active, hash)
		}
	}
	present := make(map[string]bool, len(in.Snapshot.Rows))
	for _, row := range in.Snapshot.Rows {
		present[row.Hash] = true
	}
	for _, key := range in.Memory.Keys() {
		if strings.HasPrefix(key, heldKey) && !present[key[len(heldKey):]] {
			in.Memory.Delete(key)
		}
	}
	return actions, nil
}

// minutes formats a span like the console: "45m", "5h 03m", "2d 04h".
func minutes(m int64) string {
	d := time.Duration(m) * time.Minute
	switch {
	case d < time.Hour:
		return fmt.Sprintf("%dm", m)
	case d < 24*time.Hour:
		return fmt.Sprintf("%dh %02dm", m/60, m%60)
	}
	return fmt.Sprintf("%dd %02dh", m/1440, m%1440/60)
}
