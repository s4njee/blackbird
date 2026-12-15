package engine

import (
	"context"
	"errors"
	"log/slog"
	"maps"
	"slices"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"blackbird/web/internal/rpc"
)

const (
	activeView   = "rstorrent_active"
	activeFilter = "or={d.up.rate=,d.down.rate=,d.hashing=}"
	visibleLimit = 200
	loadWindow   = 10 * time.Second
	maxBackoff   = 3
)

// PollIntervals overrides desktop polling defaults. Zero selects the default.
// Active and Full normally scale with torrent count.
type PollIntervals struct {
	Visible, Active, Full, Static, Swarm, Global, Detail time.Duration
	IdleActive, IdleFull, IdleGlobal                     time.Duration
}

type Config struct {
	Intervals        PollIntervals
	Logger           *slog.Logger
	OnUpdate         func(Update) // Called serially outside engine locks. Return promptly.
	PersistEvents    bool
	QueueOwner       string // Local instance identity supplied by the lease coordinator.
	ManageQueueLease bool   // Coordinate ownership with other clients on the daemon.
}

type DetailTab uint8

const (
	General DetailTab = iota
	PeerDetails
	FileDetails
	TrackerDetails
	LogDetails
)

type Focus struct {
	Hash string
	Tab  DetailTab
}

type Interest struct {
	Visible []ID
	Focus   Focus
}

type Detail struct {
	Focus
	Rows         [][]rpc.Cell
	Fields       []rpc.Result // General detail, in generalFields order.
	NextAnnounce int64        // Earliest positive tracker announce time for General.
}

type GlobalStats struct {
	DownRate, UpRate, DownLimit, UpLimit, DownTotal, UpTotal uint64
	ListenPort                                               int64
	DHTNodes                                                 *int64
	PEX                                                      *bool
	DefaultDirectory                                         string
}

type PollStats struct {
	Torrents                     int
	Since                        time.Time
	MeasuredAt                   time.Time
	RPCBusy                      time.Duration
	ActiveInterval, FullInterval time.Duration
	BackoffLevel                 uint8
}

type Update struct {
	Delta      Delta
	Global     *GlobalStats
	Detail     *Detail
	Command    *CommandReport
	Event      *Event
	Connection *ConnectionState
	Queue      *QueueState
}

type Snapshot struct {
	Epoch      string
	Rows       []Torrent
	Global     GlobalStats
	Aggregates Aggregates
	Connection ConnectionState
	Queue      QueueState
}

type sessionRPC interface {
	Info() rpc.DaemonInfo
	Batch(context.Context, []rpc.Call, map[int]rpc.RowFunc) ([]rpc.Result, error)
	SystemBatch(context.Context, []rpc.Call) ([]rpc.Result, error)
	ReadRows(context.Context, rpc.RowRequest, rpc.RowFunc) (int, error)
}

// Engine owns one polling loop per daemon. Clients supply viewing interests.
// Run serializes all daemon activity and publishes updates after committing data.
type Engine struct {
	config Config
	dial   func(context.Context) (sessionRPC, error)
	wake   chan struct{}

	mu               sync.RWMutex
	running          bool
	connection       ConnectionState
	commands         []queuedCommand
	nextCommand      uint64
	store            *Store
	browsers         map[string]Interest
	globals          GlobalStats
	stats            PollStats
	history          rateHistory
	events           *eventLog
	modelLoaded      bool
	transferSchedule *TransferSchedule
	queueConfig      QueueConfig
	queueLease       QueueLease
	refresh          atomic.Bool
	tiers            map[string]TierStat
}

// Refresh asks for a full inventory poll now, e.g. after adding torrents
// outside the command queue.
func (e *Engine) Refresh() {
	e.refresh.Store(true)
	e.signal()
}

func New(transport *rpc.Transport, protocol rpc.Protocol, config Config) *Engine {
	return newEngine(func(ctx context.Context) (sessionRPC, error) {
		return rpc.Connect(ctx, transport, protocol, config.Logger)
	}, config)
}

func newEngine(dial func(context.Context) (sessionRPC, error), config Config) *Engine {
	if config.Logger == nil {
		config.Logger = slog.Default()
	}
	return &Engine{
		config: config, dial: dial, wake: make(chan struct{}, 1), store: NewStore(0),
		browsers: make(map[string]Interest), history: newRateHistory(), events: newEventLog(),
		connection:  ConnectionState{Phase: Disconnected},
		queueConfig: DefaultQueueConfig(),
	}
}

func (e *Engine) SetInterest(browser string, interest Interest) {
	interest.Visible = slices.Clone(interest.Visible)
	interest.Focus.Hash = rowHash(interest.Focus.Hash)
	e.mu.Lock()
	e.browsers[browser] = interest
	e.mu.Unlock()
	e.signal()
}

func (e *Engine) RemoveBrowser(browser string) {
	e.mu.Lock()
	delete(e.browsers, browser)
	e.mu.Unlock()
	e.signal()
}

func (e *Engine) signal() {
	select {
	case e.wake <- struct{}{}:
	default:
	}
}

func (e *Engine) Snapshot() Snapshot {
	e.mu.RLock()
	defer e.mu.RUnlock()
	rows := make([]Torrent, 0, e.store.Len())
	return Snapshot{
		Epoch: e.store.Epoch(), Rows: slices.AppendSeq(rows, e.store.Rows()),
		Global: copyGlobal(e.globals), Aggregates: e.store.Aggregates(),
		Connection: e.connection,
		Queue:      e.queueState(time.Now()),
	}
}

func (e *Engine) PollStats() PollStats {
	e.mu.RLock()
	defer e.mu.RUnlock()
	return e.stats
}

func copyGlobal(stats GlobalStats) GlobalStats {
	if stats.PEX != nil {
		pex := *stats.PEX
		stats.PEX = &pex
	}
	if stats.DHTNodes != nil {
		nodes := *stats.DHTNodes
		stats.DHTNodes = &nodes
	}
	return stats
}

func (e *Engine) emit(update Update) {
	if e.config.OnUpdate != nil {
		e.config.OnUpdate(update)
	}
}

func (e *Engine) publishDelta(delta Delta) {
	e.publish(Update{Delta: delta})
}

func (e *Engine) publish(update Update) {
	events := update.Delta.events
	update.Delta.events = nil
	if !update.Delta.Empty() || update.Connection != nil {
		e.emit(update)
	}
	for _, event := range events {
		e.record(event)
	}
}

type scheduler struct {
	engine           *Engine
	client           sessionRPC
	active           bool
	noFilteredStatic bool
	logFaults        map[string]string

	busy, windowBusy          time.Duration
	sessionStart, windowStart time.Time
	backoff                   uint8
	reconcile                 map[string]struct{}
	refreshFull               bool
	refreshStatic             bool
	queue                     queueRunner
	transferConfig            *TransferSchedule
	transferMode              ScheduleMode
	transferNext              time.Time
}

func (s *scheduler) run(ctx context.Context) error {
	var active, global, visible, detail, swarm, tick, lastSwarm time.Time
	refreshed := time.Now()
	lastFull := refreshed
	count := s.engine.count()
	idle := s.engine.idle()
	config := s.engine.config.Intervals
	full := lastFull.Add(config.full(count, idle))
	static := refreshed.Add(interval(config.Static, 10*time.Minute))
	timer := time.NewTimer(0)
	defer timer.Stop()
	for ctx.Err() == nil {
		if err := s.drainCommands(ctx); err != nil {
			return err
		}
		now := time.Now()
		if changed := s.engine.idle(); changed != idle {
			idle = changed
			full, active, global, visible, detail = now, now, now, now, now
		}
		if s.engine.refresh.Swap(false) {
			s.refreshFull, s.refreshStatic = true, true
		}
		pollFull := s.refreshFull || len(s.reconcile) > visibleLimit || !now.Before(full)
		if pollFull {
			pollErr := s.pollFull(ctx)
			if err := s.soft("T2", pollErr); err != nil {
				return err
			}
			if pollErr == nil || len(s.reconcile) > visibleLimit {
				clear(s.reconcile)
			}
			count = s.engine.count()
			lastFull = now
			full = now.Add(config.full(count, idle) << s.backoff)
			s.refreshFull = false
		}
		refreshStatic := s.refreshStatic || !now.Before(static)
		if refreshStatic || pollFull && s.engine.needsStatic() {
			if err := s.soft("T3", s.pollStatic(ctx, refreshStatic)); err != nil {
				return err
			}
			if refreshStatic {
				static = now.Add(interval(config.Static, 10*time.Minute))
				s.refreshStatic = false
			}
		}
		if !now.Before(global) {
			if err := s.soft("Global", s.pollGlobal(ctx)); err != nil {
				return err
			}
			global = now.Add(config.global(idle))
		}
		if s.active && !now.Before(active) {
			if err := s.soft("T1", s.pollActive(ctx)); err != nil {
				return err
			}
			active = now.Add(config.active(count, idle))
		}
		if !idle && (!now.Before(visible) || !now.Before(detail)) {
			hashes, focuses := s.engine.interests()
			if !now.Before(visible) {
				if err := s.soft("T0", s.pollVisible(ctx, hashes)); err != nil {
					return err
				}
				visible = now.Add(interval(config.Visible, time.Second))
			}
			if !now.Before(detail) {
				for _, focus := range focuses {
					if err := s.soft("Detail", s.pollDetail(ctx, focus)); err != nil {
						return err
					}
				}
				detail = now.Add(interval(config.Detail, time.Second))
			}
		}
		if len(s.reconcile) != 0 {
			hashes := slices.Sorted(maps.Keys(s.reconcile))
			if err := s.soft("command reconciliation", s.pollVisible(ctx, hashes)); err != nil {
				return err
			}
			clear(s.reconcile)
		}
		if !now.Before(swarm) {
			if err := s.soft("T4", s.pollSwarm(ctx)); err != nil {
				return err
			}
			lastSwarm = now
			swarm = now.Add(interval(config.Swarm, time.Minute) << s.backoff)
		}
		if !now.Before(tick) {
			updated := time.Now()
			if err := s.soft("Queue lease", s.refreshQueueLease(ctx, updated)); err != nil {
				return err
			}
			if err := s.soft("Transfer schedule", s.runTransferSchedule(ctx, updated)); err != nil {
				return err
			}
			if err := s.soft("Queue", s.runQueue(ctx, updated)); err != nil {
				return err
			}
			s.engine.tick(now)
			if s.adapt(updated) {
				full = lastFull.Add(config.full(count, idle) << s.backoff)
				swarm = lastSwarm.Add(interval(config.Swarm, time.Minute) << s.backoff)
			}
			s.engine.setPollStats(PollStats{
				Since: s.sessionStart, MeasuredAt: updated, Torrents: count, RPCBusy: s.busy, BackoffLevel: s.backoff,
				ActiveInterval: config.active(count, idle), FullInterval: config.full(count, idle) << s.backoff,
			})
			tick = now.Add(time.Second)
		}
		next := earliest(full, static, global, swarm, tick)
		if s.active {
			next = earliest(next, active)
		}
		if !idle {
			next = earliest(next, visible, detail)
		}
		timer.Reset(max(0, time.Until(next)))
		select {
		case <-ctx.Done():
		case <-s.engine.wake:
		case <-timer.C:
		}
	}
	return ctx.Err()
}

func earliest(first time.Time, others ...time.Time) time.Time {
	for _, value := range others {
		if value.Before(first) {
			first = value
		}
	}
	return first
}

func interval(configured, fallback time.Duration) time.Duration {
	if configured > 0 {
		return configured
	}
	return fallback
}

func (i PollIntervals) active(count int, idle bool) time.Duration {
	if idle {
		return interval(i.IdleActive, 5*time.Second)
	}
	fallback := time.Second
	if count > 5_000 {
		fallback = 2 * time.Second
	}
	return interval(i.Active, fallback)
}

func (i PollIntervals) full(count int, idle bool) time.Duration {
	if idle {
		return interval(i.IdleFull, 30*time.Second)
	}
	fallback := 5 * time.Second
	if count >= 5_000 {
		fallback = time.Duration(max(10, count/1000)) * time.Second
	}
	return interval(i.Full, fallback)
}

func (i PollIntervals) global(idle bool) time.Duration {
	if idle {
		return interval(i.IdleGlobal, 5*time.Second)
	}
	return interval(i.Global, time.Second)
}

func (e *Engine) setPollStats(stats PollStats) {
	e.mu.Lock()
	e.stats = stats
	e.mu.Unlock()
}

func (e *Engine) count() int {
	e.mu.RLock()
	defer e.mu.RUnlock()
	return e.store.Len()
}

func (e *Engine) idle() bool {
	e.mu.RLock()
	defer e.mu.RUnlock()
	return len(e.browsers) == 0
}

func (e *Engine) needsStatic() bool {
	e.mu.RLock()
	defer e.mu.RUnlock()
	return e.store.pendingStatic != 0
}

func (e *Engine) interests() (hashes []string, focuses []Focus) {
	e.mu.RLock()
	defer e.mu.RUnlock()
	visible := make(map[ID]struct{}, visibleLimit)
	focused := make(map[Focus]struct{})
	for _, browser := range e.browsers {
		for _, id := range browser.Visible {
			if int(id) < len(e.store.static) && e.store.static[id].Hash != "" {
				visible[id] = struct{}{}
			}
		}
		if _, ok := e.store.ID(browser.Focus.Hash); ok && browser.Focus.Tab < LogDetails {
			focused[browser.Focus] = struct{}{}
		}
	}
	ids := make([]ID, 0, len(visible))
	for id := range visible {
		ids = append(ids, id)
	}
	slices.Sort(ids)
	for _, id := range ids[:min(len(ids), visibleLimit)] {
		hashes = append(hashes, e.store.static[id].Hash)
	}
	for focus := range focused {
		focuses = append(focuses, focus)
	}
	slices.SortFunc(focuses, func(a, b Focus) int {
		if cmp := strings.Compare(a.Hash, b.Hash); cmp != 0 {
			return cmp
		}
		return int(a.Tab) - int(b.Tab)
	})
	return hashes, focuses
}

func (s *scheduler) soft(tier string, err error) error {
	if err == nil {
		delete(s.logFaults, tier)
		return nil
	}
	var transport *rpc.TransportError
	if errors.As(err, &transport) || errors.Is(err, context.Canceled) {
		return err
	}
	if s.logFaults[tier] != err.Error() {
		s.logFaults[tier] = err.Error()
		s.engine.config.Logger.Warn("rtorrent poll failed", "tier", tier, "error", err)
	}
	return nil
}

func (s *scheduler) adapt(now time.Time) bool {
	elapsed := now.Sub(s.windowStart)
	if elapsed < loadWindow {
		return false
	}
	busy := float64(s.windowBusy) / float64(elapsed)
	s.windowStart, s.windowBusy = now, 0
	previous := s.backoff
	switch {
	case busy > 0.10 && s.backoff < maxBackoff:
		s.backoff++
	case busy < 0.05 && s.backoff > 0:
		s.backoff--
	}
	return previous != s.backoff
}

// TierStat is the polling work one tier has done since the engine started.
type TierStat struct {
	Polls uint64
	RPC   time.Duration // time spent waiting for rtorrent
}

// tier attributes the RPC time spent until the returned func runs.
func (s *scheduler) tier(name string) func() {
	start := s.busy
	return func() {
		elapsed := s.busy - start
		s.engine.mu.Lock()
		if s.engine.tiers == nil {
			s.engine.tiers = map[string]TierStat{}
		}
		stat := s.engine.tiers[name]
		stat.Polls++
		stat.RPC += elapsed
		s.engine.tiers[name] = stat
		s.engine.mu.Unlock()
	}
}

// TierStats copies the per-tier totals for /metrics.
func (e *Engine) TierStats() map[string]TierStat {
	e.mu.RLock()
	defer e.mu.RUnlock()
	return maps.Clone(e.tiers)
}

func (s *scheduler) addBusy(start time.Time) {
	elapsed := time.Since(start)
	s.busy += elapsed
	s.windowBusy += elapsed
}

func (e *Engine) applySlim(rows []SlimRow, scope Scope) {
	e.mu.Lock()
	delta := e.store.ApplySlim(rows, scope)
	if scope == Full {
		e.initializeModel(&delta)
	}
	e.mu.Unlock()
	e.publishDelta(delta)
}

func (e *Engine) tick(now time.Time) {
	e.mu.Lock()
	delta := e.store.Tick(now)
	e.history.record(now, e.globals, e.store)
	e.mu.Unlock()
	e.publishDelta(delta)
}

// Rows copies the live rows for ids, skipping ids that no longer exist.
func (e *Engine) Rows(ids []ID) []Torrent {
	e.mu.RLock()
	defer e.mu.RUnlock()
	rows := make([]Torrent, 0, len(ids))
	for _, id := range ids {
		if row, ok := e.store.Get(id); ok {
			rows = append(rows, row)
		}
	}
	return rows
}

// Epoch identifies the store; ids are only meaningful within one epoch.
func (e *Engine) Epoch() string {
	e.mu.RLock()
	defer e.mu.RUnlock()
	return e.store.Epoch()
}

// GeneralFields lists the columns of Detail.Fields for the General tab.
func GeneralFields() []rpc.DownloadField { return slices.Clone(generalFields) }

// Torrent copies one live row by info hash.
func (e *Engine) Torrent(hash string) (Torrent, bool) {
	e.mu.RLock()
	defer e.mu.RUnlock()
	id, ok := e.store.ID(rowHash(hash))
	if !ok {
		return Torrent{}, false
	}
	return e.store.Get(id)
}
