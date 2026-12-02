package api

import (
	"context"
	"errors"
	"fmt"
	"maps"
	"net/http"
	"strings"
	"sync"
	"time"

	"blackbird/web/internal/automation"
	"blackbird/web/internal/engine"
	"blackbird/web/internal/fsops"
	"blackbird/web/internal/httpx"
	"blackbird/web/internal/rpc"
	"blackbird/web/internal/settings"
	"blackbird/web/protocol"
)

// Share limits (E31.1, docs/spec/share-limits.md): the label and global
// levels live in the state file; the torrent level in d.custom; the global
// ratio is rtorrent's seeding ratio group.

func (st *stateStore) shareLimits() automation.LimitSettings {
	st.mu.Lock()
	defer st.mu.Unlock()
	copied := st.data.ShareLimits
	copied.Labels = maps.Clone(copied.Labels)
	return copied
}

func (st *stateStore) setShareLimits(l automation.LimitSettings) error {
	st.mu.Lock()
	defer st.mu.Unlock()
	st.data.ShareLimits = l
	return st.saveLocked()
}

// ratioGroupCache keeps rtorrent's ratio group settings for a short while;
// the rule asks every evaluation.
type ratioGroupCache struct {
	mu    sync.Mutex
	at    time.Time
	group automation.RatioGroup
}

const ratioGroupFresh = 30 * time.Second

// ratioGroup reads rtorrent's seeding ratio group (docs/spec/automation.md).
func (s *Server) ratioGroup(ctx context.Context) (automation.RatioGroup, error) {
	s.ratioCache.mu.Lock()
	defer s.ratioCache.mu.Unlock()
	if !s.ratioCache.at.IsZero() && time.Since(s.ratioCache.at) < ratioGroupFresh {
		return s.ratioCache.group, nil
	}
	client, err := s.daemon.Client(ctx)
	if err != nil {
		return automation.RatioGroup{}, err
	}
	names := []string{settings.RatioEnabled, settings.RatioMin, settings.RatioMax, settings.RatioUpload}
	calls := make([]rpc.Call, len(names))
	for i, name := range names {
		calls[i] = rpc.Call{Method: name, Params: []any{""}}
	}
	results, err := client.Batch(ctx, calls, nil)
	if err != nil {
		return automation.RatioGroup{}, err
	}
	value := func(i int) (int64, error) {
		if results[i].Fault != nil {
			return 0, results[i].Fault
		}
		n, ok := results[i].Value.(int64)
		if !ok {
			return 0, fmt.Errorf("%s isn't a number", names[i])
		}
		return n, nil
	}
	group := automation.RatioGroup{}
	// A missing variable means no Blackbird client turned the group on.
	enabled, _ := value(0)
	group.Enabled = enabled != 0
	if group.MinPercent, err = value(1); err != nil {
		return automation.RatioGroup{}, err
	}
	if group.MaxPercent, err = value(2); err != nil {
		return automation.RatioGroup{}, err
	}
	if group.UploadBytes, err = value(3); err != nil {
		return automation.RatioGroup{}, err
	}
	s.ratioCache.group, s.ratioCache.at = group, time.Now()
	return group, nil
}

// forgetRatioGroup makes the next read ask rtorrent again.
func (s *Server) forgetRatioGroup() {
	s.ratioCache.mu.Lock()
	s.ratioCache.at = time.Time{}
	s.ratioCache.mu.Unlock()
}

func (s *Server) getShareLimits(w http.ResponseWriter, r *http.Request) {
	out := shareLimitsOut(s.state.shareLimits())
	if s.daemon != nil {
		if group, err := s.ratioGroup(r.Context()); err == nil {
			ratio := float64(-1)
			if group.Enabled {
				ratio = float64(group.MinPercent) / 100
			}
			out.Global.Ratio = &ratio
		}
	}
	httpx.WriteJSON(w, http.StatusOK, out)
}

func shareLimitsOut(l automation.LimitSettings) protocol.ShareLimitSettings {
	out := protocol.ShareLimitSettings{Global: l.Global, Labels: l.Labels, MinimumSeedingMinutes: l.MinimumSeedingMinutes}
	if out.Labels == nil {
		out.Labels = map[string]protocol.ShareLimits{}
	}
	return out
}

func (s *Server) putShareLimits(w http.ResponseWriter, r *http.Request) {
	var request protocol.ShareLimitSettings
	if !httpx.DecodeJSON(w, r, &request) {
		return
	}
	if err := validShareLimitSettings(request); err != nil {
		httpx.Error(w, http.StatusBadRequest, "%v", err)
		return
	}
	saved := automation.LimitSettings{Global: request.Global, MinimumSeedingMinutes: request.MinimumSeedingMinutes}
	for label, limits := range request.Labels {
		if limits != (protocol.ShareLimits{}) {
			if saved.Labels == nil {
				saved.Labels = map[string]protocol.ShareLimits{}
			}
			saved.Labels[label] = limits
		}
	}
	if err := s.state.setShareLimits(saved); err != nil {
		httpx.Error(w, http.StatusInternalServerError, "%v", err)
		return
	}
	s.audit(r, "share-limits", nil, "labels", len(saved.Labels))
	if s.automation != nil {
		s.automation.Nudge()
	}
	s.getShareLimits(w, r)
}

func validShareLimitSettings(request protocol.ShareLimitSettings) error {
	if request.Global.Ratio != nil {
		return errors.New("the global ratio is rtorrent's ratio group; set it in Settings › Queue")
	}
	if err := automation.ValidLimits(request.Global); err != nil {
		return fmt.Errorf("global: %w", err)
	}
	if m := request.MinimumSeedingMinutes; m < 0 || m > 5_256_000 {
		return errors.New("minimumSeedingMinutes must be from 0 to 5256000")
	}
	if len(request.Labels) > 10_000 {
		return errors.New("at most 10,000 labels")
	}
	for label, limits := range request.Labels {
		if strings.TrimSpace(label) == "" {
			return errors.New("label limits need a label name")
		}
		if err := automation.ValidLimits(limits); err != nil {
			return fmt.Errorf("label %q: %w", label, err)
		}
	}
	return nil
}

// removeDataFor removes one torrent and its data for the share limits, with
// the same checks as the console's Remove + data.
func (s *Server) removeDataFor(ctx context.Context, hash string) error {
	if s.roots.Empty() {
		return fsops.ErrNoRoots
	}
	rows, paths, failed, err := s.fileTargets(protocol.Targets{Hashes: []string{hash}})
	if err != nil {
		return err
	}
	if len(failed) > 0 {
		return errors.New(failed[0].Fault)
	}
	if len(rows) == 0 {
		return errors.New("torrent is not in rtorrent's session")
	}
	s.log.Info("audit", "user", automation.User, "address", "server", "action", "remove-with-data", "count", 1, "hashes", []string{hash}, "trash", s.cfg.TrashDir != "")
	report, err := automationExecutor{s}.Command(ctx, engine.Command{UserID: automation.User, Action: engine.Remove, Hashes: []string{hash}})
	if err != nil {
		return err
	}
	for _, result := range report.Results {
		if result.Error != "" {
			return errors.New(result.Error)
		}
	}
	if err := fsops.Remove(paths[0], s.cfg.TrashDir); err != nil {
		return errors.New("removed from rtorrent, but deleting the data failed: " + err.Error())
	}
	s.log.Info("removed torrent data", "user", automation.User, "hash", hash, "path", paths[0], "trash", s.cfg.TrashDir != "")
	return nil
}

// cachedRatioGroup returns the last ratio group read, without asking
// rtorrent; false when it was never read.
func (s *Server) cachedRatioGroup() (automation.RatioGroup, bool) {
	s.ratioCache.mu.Lock()
	defer s.ratioCache.mu.Unlock()
	return s.ratioCache.group, !s.ratioCache.at.IsZero()
}

// effectiveLimits resolves a torrent's levels for the console. It never
// waits on rtorrent: the ratio group comes from the cache the rule keeps warm.
func (s *Server) effectiveLimits(t engine.Torrent) *protocol.EffectiveShareLimits {
	settings := s.state.shareLimits()
	e := automation.Resolve(t, settings)
	out := &protocol.EffectiveShareLimits{
		Action:                protocol.EffectiveAction{Value: e.Action.Value, From: e.Action.From},
		MinimumSeedingMinutes: settings.MinimumSeedingMinutes,
		Label:                 t.Label,
	}
	if e.Ratio.From != "" {
		out.Ratio = &protocol.EffectiveLimit{Value: e.Ratio.Value, From: e.Ratio.From}
	} else if group, ok := s.cachedRatioGroup(); ok && group.Enabled {
		out.Ratio = &protocol.EffectiveLimit{Value: float64(group.MinPercent) / 100, From: "rtorrent"}
	}
	if e.SeedingMinutes.From != "" {
		out.SeedingMinutes = &protocol.EffectiveLimit{Value: float64(e.SeedingMinutes.Value), From: e.SeedingMinutes.From}
	}
	if e.InactiveMinutes.From != "" {
		out.InactiveMinutes = &protocol.EffectiveLimit{Value: float64(e.InactiveMinutes.Value), From: e.InactiveMinutes.From}
	}
	return out
}

func (s *Server) torrentShareLimits(w http.ResponseWriter, r *http.Request) {
	torrent, ok := s.detailTorrent(w, r)
	if !ok {
		return
	}
	if s.daemon != nil {
		s.ratioGroup(r.Context()) // warm the cache; errors leave the ratio unknown
	}
	httpx.WriteJSON(w, http.StatusOK, protocol.TorrentShareLimits{
		Hash: torrent.Hash, Own: automation.ParseLimits(torrent.Limits), Effective: *s.effectiveLimits(torrent),
	})
}

// torrentLimitList lists the torrents that have limits of their own.
func (s *Server) torrentLimitList(w http.ResponseWriter, _ *http.Request) {
	out := protocol.TorrentLimitList{Torrents: map[string]protocol.ShareLimits{}}
	for _, row := range s.source.Snapshot().Rows {
		if row.Limits == "" {
			continue
		}
		if own := automation.ParseLimits(row.Limits); own != (protocol.ShareLimits{}) {
			out.Torrents[row.Hash] = own
		}
	}
	httpx.WriteJSON(w, http.StatusOK, out)
}

// previewShareLimits reports what the limits would do now with settings
// that aren't saved yet (the settings pages show it before saving).
func (s *Server) previewShareLimits(w http.ResponseWriter, r *http.Request) {
	var request protocol.ShareLimitSettings
	if !httpx.DecodeJSON(w, r, &request) {
		return
	}
	request.Global.Ratio = nil // rtorrent's group, not part of the settings
	if err := validShareLimitSettings(request); err != nil {
		httpx.Error(w, http.StatusBadRequest, "%v", err)
		return
	}
	if s.automation == nil {
		httpx.Error(w, http.StatusServiceUnavailable, "%v", errNoDaemon)
		return
	}
	proposed := automation.LimitSettings{Global: request.Global, Labels: request.Labels, MinimumSeedingMinutes: request.MinimumSeedingMinutes}
	planned, err := s.automation.Preview(r.Context(), s.limitsRule.WithSettings(proposed))
	if errors.Is(err, engine.ErrDisconnected) {
		httpx.Error(w, http.StatusServiceUnavailable, "%v", err)
		return
	}
	if err != nil {
		httpx.Error(w, http.StatusInternalServerError, "%v", err)
		return
	}
	httpx.WriteJSON(w, http.StatusOK, previewOf(planned))
}
