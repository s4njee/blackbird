package api

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io/fs"
	"net/http"
	"os"
	"path/filepath"
	"sync"
	"time"

	"blackbird/web/internal/auth"
	"blackbird/web/internal/automation"
	"blackbird/web/internal/engine"
	"blackbird/web/internal/httpx"
	"blackbird/web/internal/rpc"
	"blackbird/web/internal/settings"
	"blackbird/web/protocol"
)

// limits are KiB/s, as the settings API shows them.
type limits struct {
	Down int64 `json:"down"`
	Up   int64 `json:"up"`
}

// serverState is what the server keeps itself: its own settings, the last
// value of rtorrent keys that can't be read back, and the normal limits
// while alternative limits are on.
type serverState struct {
	Values           map[string]any              `json:"values"`
	Normal           *limits                     `json:"normal,omitempty"`
	ScheduleActive   bool                        `json:"scheduleActive"`
	TransferSchedule *protocol.TransferSchedule  `json:"transferSchedule,omitempty"`
	TransferRateMode string                      `json:"transferRateMode,omitempty"`
	DiskSpace        *protocol.DiskSpaceSettings `json:"diskSpace,omitempty"`
	// Automation is the runner's memory: what each rule already did (E28.2).
	Automation map[string]*automation.RuleState `json:"automation,omitempty"`
	// ShareLimits are the label and global share limits (E31.1).
	ShareLimits automation.LimitSettings `json:"shareLimits"`
	// WatchFolders are the watched folders (E31.4).
	WatchFolders []automation.WatchFolder `json:"watchFolders,omitempty"`
	WatchHistory []protocol.WatchImport   `json:"watchHistory,omitempty"`
	// QbtCategories are categories created through the qBittorrent API
	// (E32.2), name → save path, kept even with no torrent in them.
	QbtCategories map[string]string `json:"qbtCategories,omitempty"`
}

type stateStore struct {
	path string
	mu   sync.Mutex
	data serverState
}

func openState(path string) (*stateStore, error) {
	store := &stateStore{path: path, data: serverState{Values: map[string]any{}}}
	data, err := os.ReadFile(path)
	if errors.Is(err, fs.ErrNotExist) {
		return store, nil
	}
	if err != nil {
		return nil, err
	}
	var saved serverState
	if err := json.Unmarshal(data, &saved); err != nil {
		return nil, fmt.Errorf("state file %s is damaged: %w", path, err)
	}
	// Numbers come back as float64; normalise through the catalogue.
	for id, value := range saved.Values {
		if key, ok := settings.Lookup(id); ok {
			if normal, err := key.Validate(value); err == nil {
				store.data.Values[id] = normal
			}
		}
	}
	store.data.Normal, store.data.ScheduleActive = saved.Normal, saved.ScheduleActive
	store.data.Automation = saved.Automation
	store.data.ShareLimits = saved.ShareLimits
	store.data.WatchFolders = saved.WatchFolders
	store.data.WatchHistory = saved.WatchHistory
	store.data.TransferSchedule = saved.TransferSchedule
	store.data.TransferRateMode = saved.TransferRateMode
	store.data.DiskSpace = saved.DiskSpace
	store.data.QbtCategories = saved.QbtCategories
	return store, nil
}

// LoadAutomation and SaveAutomation keep the automation runner's memory in
// the state file. Both copy, so the runner never shares maps with a save.
func (st *stateStore) LoadAutomation() (map[string]*automation.RuleState, error) {
	st.mu.Lock()
	defer st.mu.Unlock()
	return automation.CloneState(st.data.Automation), nil
}

func (st *stateStore) SaveAutomation(state map[string]*automation.RuleState) error {
	copied := automation.CloneState(state)
	st.mu.Lock()
	defer st.mu.Unlock()
	st.data.Automation = copied
	return st.saveLocked()
}

func (st *stateStore) saveLocked() error {
	data, err := json.MarshalIndent(st.data, "", "  ")
	if err != nil {
		return err
	}
	if err := os.MkdirAll(filepath.Dir(st.path), 0o700); err != nil {
		return err
	}
	tmp := st.path + ".tmp"
	if err := os.WriteFile(tmp, data, 0o600); err != nil {
		return err
	}
	return os.Rename(tmp, st.path)
}

func (st *stateStore) value(id string) (any, bool) {
	st.mu.Lock()
	defer st.mu.Unlock()
	v, ok := st.data.Values[id]
	return v, ok
}

func intValue(v any, fallback int64) int64 {
	if n, ok := v.(int64); ok {
		return n
	}
	return fallback
}

func boolValue(v any) bool {
	b, _ := v.(bool)
	return b
}

// queueConfig builds the engine's queue settings from the stored values.
func (st *stateStore) queueConfig() engine.QueueConfig {
	st.mu.Lock()
	defer st.mu.Unlock()
	config := engine.DefaultQueueConfig()
	v := st.data.Values
	config.Enabled = boolValue(v[settings.QueueOn])
	config.MaxDownloads = uint32(intValue(v[settings.QueueDown], int64(config.MaxDownloads)))
	config.MaxSeeds = uint32(intValue(v[settings.QueueSeeds], int64(config.MaxSeeds)))
	config.SlowKiB = uint32(intValue(v[settings.QueueSlow], int64(config.SlowKiB)))
	config.SlowMinutes = uint32(intValue(v[settings.QueueSlowM], int64(config.SlowMinutes)))
	return config
}

// readSettings returns every catalogue value: rtorrent's from its getters,
// the rest from the state file. While alternative limits are on, the
// limit keys report the normal limits, which is what they edit.
func (s *Server) readSettings(ctx context.Context) (map[string]any, error) {
	values := map[string]any{}
	var calls []rpc.Call
	var keys []settings.Key
	for _, key := range settings.Catalogue {
		if key.Getter != "" {
			calls, keys = append(calls, rpc.Call{Method: key.Getter}), append(keys, key)
		}
	}
	client, err := s.daemon.Client(ctx)
	if err != nil {
		return nil, s.daemon.check(err)
	}
	results, err := client.Batch(ctx, calls, nil)
	if err != nil {
		return nil, s.daemon.check(err)
	}
	for i, key := range keys {
		if results[i].Fault == nil {
			if value, ok := key.FromDaemon(results[i].Value); ok {
				values[key.ID] = value
			}
		}
	}
	if template, installed, err := s.moveTemplate(ctx); err == nil && installed {
		values[settings.MoveCompleted] = template
	} else if err == nil {
		// Not installed yet: a value the server kept before the rule existed, or none.
		s.state.mu.Lock()
		legacy, _ := s.state.data.Values[settings.MoveCompleted].(string)
		s.state.mu.Unlock()
		values[settings.MoveCompleted] = legacy
	}
	if _, known := values[settings.RatioEnabled]; !known {
		// The variable exists only once a client turned the rule on or off.
		values[settings.RatioEnabled] = false
	}
	s.state.mu.Lock()
	defer s.state.mu.Unlock()
	for _, key := range settings.Catalogue {
		if _, have := values[key.ID]; have {
			continue
		}
		if v, ok := s.state.data.Values[key.ID]; ok {
			values[key.ID] = v
		} else if key.Server {
			values[key.ID] = serverDefault(key)
		} else {
			values[key.ID] = nil // write-only and never set from here
		}
	}
	if normal := s.state.data.Normal; normal != nil {
		values[settings.DownLimit], values[settings.UpLimit] = normal.Down, normal.Up
	}
	return values, nil
}

func serverDefault(key settings.Key) any {
	switch key.Kind {
	case settings.Boolean:
		return false
	case settings.Integer:
		defaults := engine.DefaultQueueConfig()
		switch key.ID {
		case settings.QueueDown:
			return int64(defaults.MaxDownloads)
		case settings.QueueSeeds:
			return int64(defaults.MaxSeeds)
		case settings.QueueSlow:
			return int64(defaults.SlowKiB)
		case settings.QueueSlowM:
			return int64(defaults.SlowMinutes)
		}
		return int64(0)
	}
	return ""
}

func (s *Server) getSettings(w http.ResponseWriter, r *http.Request) {
	if s.daemon == nil {
		httpx.Error(w, http.StatusServiceUnavailable, "%v", errNoDaemon)
		return
	}
	values, err := s.readSettings(r.Context())
	if err != nil {
		s.daemonError(w, err)
		return
	}
	polls := s.daemon.engine.PollStats()
	httpx.WriteJSON(w, http.StatusOK, protocol.Settings{Values: values, Catalogue: settings.Describe(), Polling: &protocol.PollingSettings{
		ActiveMS: polls.ActiveInterval.Milliseconds(), FullMS: polls.FullInterval.Milliseconds(), Backoff: polls.BackoffLevel, Overrides: s.cfg.Polling.Overrides(),
	}})
}

func (s *Server) patchSettings(w http.ResponseWriter, r *http.Request) {
	if s.daemon == nil {
		httpx.Error(w, http.StatusServiceUnavailable, "%v", errNoDaemon)
		return
	}
	var request protocol.Settings
	if !httpx.DecodeJSON(w, r, &request) {
		return
	}
	result := protocol.SettingsResult{Failed: []protocol.SettingFailure{}}
	valid := map[string]any{}
	for id, raw := range request.Values {
		key, ok := settings.Lookup(id)
		if !ok {
			result.Failed = append(result.Failed, protocol.SettingFailure{Key: id, Fault: "unknown setting"})
			continue
		}
		value, err := key.Validate(raw)
		if err != nil {
			result.Failed = append(result.Failed, protocol.SettingFailure{Key: id, Fault: err.Error()})
			continue
		}
		valid[id] = value
	}
	principal, _ := auth.PrincipalFrom(r.Context())
	changed := make([]string, 0, len(valid))
	// Apply in catalogue order, one at a time, so a failure is per key.
	for _, key := range settings.Catalogue {
		value, ok := valid[key.ID]
		if !ok {
			continue
		}
		if err := s.applySetting(r.Context(), key, value); err != nil {
			result.Failed = append(result.Failed, protocol.SettingFailure{Key: key.ID, Fault: err.Error()})
			continue
		}
		changed = append(changed, key.ID)
	}
	if len(changed) > 0 {
		s.log.Info("audit", "user", principal.Name, "address", s.auth.ClientIP(r), "action", "settings", "keys", changed)
	}
	values, err := s.readSettings(r.Context())
	if err != nil {
		s.daemonError(w, err)
		return
	}
	result.Values = values
	httpx.WriteJSON(w, http.StatusOK, result)
}

func (s *Server) setDaemon(ctx context.Context, setter string, args ...any) error {
	return s.callOne(ctx, rpc.Call{Method: setter, Params: append([]any{""}, args...)})
}

// applySetting writes one validated value.
func (s *Server) applySetting(ctx context.Context, key settings.Key, value any) error {
	st := s.state
	switch key.ID {
	case settings.RatioEnabled, settings.RatioMin, settings.RatioMax, settings.RatioUpload:
		// The share limits read the ratio group; let them see the change.
		defer s.forgetRatioGroup()
	}
	switch key.ID {
	case settings.DownLimit, settings.UpLimit:
		st.mu.Lock()
		normal := st.data.Normal
		if normal != nil {
			// Alternative limits are on: change the limit they restore.
			if key.ID == settings.DownLimit {
				normal.Down = value.(int64)
			} else {
				normal.Up = value.(int64)
			}
			err := st.saveLocked()
			st.mu.Unlock()
			return err
		}
		st.mu.Unlock()
	case settings.AltEnabled:
		s.scheduleMu.Lock()
		defer s.scheduleMu.Unlock()
		return s.setAlt(ctx, value.(bool))
	case settings.RatioEnabled:
		return s.setRatioGroup(ctx, value.(bool))
	case settings.MoveCompleted:
		return s.setMoveTemplate(ctx, value.(string))
	case settings.IncompleteDir:
		if dir := value.(string); dir != "" {
			if _, _, err := s.roots.Resolve(dir); err != nil {
				return fmt.Errorf("the incomplete folder must be inside a download root: %w", err)
			}
		}
	}
	if key.Server {
		st.mu.Lock()
		st.data.Values[key.ID] = value
		altOn := st.data.Normal != nil
		err := st.saveLocked()
		st.mu.Unlock()
		if err != nil {
			return err
		}
		switch key.ID {
		case settings.AltDown, settings.AltUp:
			if altOn {
				return s.applyAltLimits(ctx)
			}
		case settings.QueueOn, settings.QueueDown, settings.QueueSeeds, settings.QueueSlow, settings.QueueSlowM:
			s.daemon.engine.SetQueue(st.queueConfig())
		}
		return nil
	}
	if err := s.setDaemon(ctx, key.Setter, key.Args(value)...); err != nil {
		var fault *rpc.Fault
		if errors.As(err, &fault) {
			return errors.New("rtorrent refused: " + fault.Message)
		}
		return err
	}
	if key.Getter == "" {
		st.mu.Lock()
		st.data.Values[key.ID] = value
		err := st.saveLocked()
		st.mu.Unlock()
		return err
	}
	return nil
}

// setAlt turns alternative limits on or off. Turning them on remembers the
// normal limits so turning them off restores them exactly.
func (s *Server) setAlt(ctx context.Context, on bool) error {
	return s.setRateMode(ctx, on, s.altCaps(engine.ScheduleAlt))
}

func (s *Server) setRateMode(ctx context.Context, on bool, caps limits) error {

	st := s.state
	st.mu.Lock()
	wasOn := st.data.Normal != nil
	st.mu.Unlock()
	switch {
	case on && !wasOn:
		current, err := s.readLimits(ctx)
		if err != nil {
			return err
		}
		st.mu.Lock()
		st.data.Normal = &current
		st.data.Values[settings.AltEnabled] = true
		err = st.saveLocked()
		st.mu.Unlock()
		if err != nil {
			return err
		}
		if err := s.writeLimits(ctx, caps); err != nil {
			return err
		}
	case on && wasOn:
		if err := s.writeLimits(ctx, caps); err != nil {
			return err
		}
	case !on && wasOn:
		st.mu.Lock()
		normal := *st.data.Normal
		st.mu.Unlock()
		if err := s.writeLimits(ctx, normal); err != nil {
			return err
		}
		st.mu.Lock()
		st.data.Normal = nil
		st.data.Values[settings.AltEnabled] = false
		err := st.saveLocked()
		st.mu.Unlock()
		if err != nil {
			return err
		}
	}
	s.hub.SetAltLimits(on)
	return nil
}

func (s *Server) applyAltLimits(ctx context.Context) error {
	s.state.mu.Lock()
	mode := engine.ScheduleMode(s.state.data.TransferRateMode)
	s.state.mu.Unlock()
	return s.writeLimits(ctx, s.altCaps(mode))
}

func (s *Server) altCaps(mode engine.ScheduleMode) limits {
	if i := mode.ProfileIndex(); i >= 0 {
		if schedule := s.state.transferSchedule(); schedule != nil && len(schedule.Profiles) > i {
			profile := schedule.Profiles[i]
			return limits{Down: profile.DownKiB, Up: profile.UpKiB}
		}
	}
	down, _ := s.state.value(settings.AltDown)
	up, _ := s.state.value(settings.AltUp)
	return limits{Down: intValue(down, 0), Up: intValue(up, 0)}
}

func (s *Server) readLimits(ctx context.Context) (limits, error) {
	client, err := s.daemon.Client(ctx)
	if err != nil {
		return limits{}, s.daemon.check(err)
	}
	results, err := client.Batch(ctx, []rpc.Call{rpc.ThrottleDownLimit(), rpc.ThrottleUpLimit()}, nil)
	if err != nil {
		return limits{}, s.daemon.check(err)
	}
	down, _ := results[0].Value.(int64)
	up, _ := results[1].Value.(int64)
	return limits{Down: down / 1024, Up: up / 1024}, nil
}

func (s *Server) writeLimits(ctx context.Context, l limits) error {
	return s.bulk(ctx, []rpc.Call{rpc.ThrottleDownLimitSet(l.Down * 1024), rpc.ThrottleUpLimitSet(l.Up * 1024)})
}

// altTick follows the schedule and keeps the daemon on the alternative
// limits after it restarts. The schedule acts on its edges, so a manual
// toggle holds until the next start or end of the window.
func (s *Server) altTick(ctx context.Context, now time.Time) {
	s.scheduleMu.Lock()
	defer s.scheduleMu.Unlock()
	if s.daemon == nil || s.daemon.engine.Connection().Phase != engine.Connected {
		return
	}
	mode := s.daemon.engine.TransferMode(now)
	s.state.mu.Lock()
	previousRate := s.state.data.TransferRateMode
	s.state.mu.Unlock()
	// Explicit Alternative/Normal modes replace the corresponding legacy hour.
	// Seed/Pause retain the current caps; only transfer admission changes.
	active, decide := false, false
	switch mode {
	case engine.ScheduleAlt, engine.ScheduleLimit1, engine.ScheduleLimit2, engine.ScheduleLimit3:
		active, decide = true, true
	case engine.ScheduleNormal:
		decide = true
	case engine.ScheduleLegacy:
		text, _ := s.state.value(settings.AltSchedule)
		if schedule, err := settings.ParseSchedule(fmt.Sprint(text)); err == nil {
			active, decide = schedule.Active(now), true
		} else if previousRate != "" && previousRate != string(engine.ScheduleLegacy) {
			decide = true // leaving a weekly profile restores normal caps without a legacy rule
		}
	}
	if decide {
		s.state.mu.Lock()
		edge := active != s.state.data.ScheduleActive || (s.state.data.TransferRateMode != string(mode) && (mode != engine.ScheduleLegacy || previousRate != ""))
		s.state.mu.Unlock()
		if edge {
			if err := s.setRateMode(ctx, active, s.altCaps(mode)); err != nil {
				s.log.Warn("transfer schedule bandwidth", "error", err)
			} else {
				s.state.mu.Lock()
				s.state.data.ScheduleActive = active
				s.state.data.TransferRateMode = string(mode)
				if err := s.state.saveLocked(); err != nil {
					s.log.Warn("save schedule state", "error", err)
				}
				s.state.mu.Unlock()
				s.log.Info("transfer schedule switched alternative limits", "on", active)
			}
		}
	}

	s.state.mu.Lock()
	altOn := s.state.data.Normal != nil
	capsMode := engine.ScheduleMode(s.state.data.TransferRateMode)
	s.state.mu.Unlock()
	s.hub.SetAltLimits(altOn)
	if altOn {
		global := s.source.Snapshot().Global
		caps := s.altCaps(capsMode)
		if int64(global.DownLimit) != caps.Down*1024 || int64(global.UpLimit) != caps.Up*1024 {
			if err := s.writeLimits(ctx, caps); err != nil {
				s.log.Warn("restore scheduled limits", "error", err)
			}
		}
	}
}

func (s *Server) runAltSchedule(ctx context.Context) {
	ticker := time.NewTicker(30 * time.Second)
	defer ticker.Stop()
	for {
		s.altTick(ctx, time.Now())
		s.moveTick(ctx)
		select {
		case <-ctx.Done():
			return
		case <-ticker.C:
		}
	}
}

func (s *Server) rcSnippet(w http.ResponseWriter, r *http.Request) {
	if s.daemon == nil {
		httpx.Error(w, http.StatusServiceUnavailable, "%v", errNoDaemon)
		return
	}
	values, err := s.readSettings(r.Context())
	if err != nil {
		s.daemonError(w, err)
		return
	}
	httpx.WriteJSON(w, http.StatusOK, protocol.RCSnippet{Text: settings.Snippet(values)})
}

// setRatioGroup turns rtorrent's seeding ratio group on or off and records
// it where both clients can read it (docs/spec/automation.md).
func (s *Server) setRatioGroup(ctx context.Context, on bool) error {
	toggle, flag := "group.seeding.ratio.disable", int64(0)
	if on {
		toggle, flag = "group.seeding.ratio.enable", 1
	}
	client, err := s.daemon.Client(ctx)
	if err != nil {
		return s.daemon.check(err)
	}
	results, err := client.Batch(ctx, []rpc.Call{
		{Method: "method.insert", Params: []any{"", settings.RatioEnabled, "value", int64(0)}},
		{Method: toggle, Params: []any{""}},
		{Method: settings.RatioEnabled + ".set", Params: []any{"", flag}},
	}, nil)
	if err != nil {
		return s.daemon.check(err)
	}
	// The insert faults when the variable already exists.
	for _, result := range results[1:] {
		if result.Fault != nil {
			return errors.New("rtorrent refused: " + result.Fault.Message)
		}
	}
	return nil
}
