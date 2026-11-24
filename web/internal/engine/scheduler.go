package engine

import (
	"context"
	"errors"
	"fmt"
	"log/slog"
	"maps"
	"slices"
	"strings"
	"sync"
	"time"

	"rstorrent/web/internal/rpc"
	"rstorrent/web/internal/rpc/wire"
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
	Intervals     PollIntervals
	Logger        *slog.Logger
	OnUpdate      func(Update) // Called serially outside engine locks. Return promptly.
	PersistEvents bool
	QueueOwner    string // Local instance identity supplied by the lease coordinator.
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

	mu          sync.RWMutex
	running     bool
	connection  ConnectionState
	commands    []queuedCommand
	nextCommand uint64
	store       *Store
	browsers    map[string]Interest
	globals     GlobalStats
	stats       PollStats
	history     rateHistory
	events      *eventLog
	modelLoaded bool
	queueConfig QueueConfig
	queueLease  QueueLease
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
	engine    *Engine
	client    sessionRPC
	active    bool
	logFaults map[string]string

	busy, windowBusy          time.Duration
	sessionStart, windowStart time.Time
	backoff                   uint8
	reconcile                 map[string]struct{}
	refreshFull               bool
	refreshStatic             bool
	queue                     queueRunner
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

func (s *scheduler) addBusy(start time.Time) {
	elapsed := time.Since(start)
	s.busy += elapsed
	s.windowBusy += elapsed
}

func (s *scheduler) batch(ctx context.Context, calls []rpc.Call, sinks map[int]rpc.RowFunc) ([]rpc.Result, error) {
	defer s.addBusy(time.Now())
	results, err := s.client.Batch(ctx, calls, sinks)
	if err == nil && len(results) != len(calls) {
		err = &wire.DecodeError{Detail: fmt.Sprintf("batch returned %d results for %d calls", len(results), len(calls))}
	}
	return results, err
}

func (s *scheduler) systemBatch(ctx context.Context, calls []rpc.Call) ([]rpc.Result, error) {
	defer s.addBusy(time.Now())
	results, err := s.client.SystemBatch(ctx, calls)
	if err == nil && len(results) != len(calls) {
		err = &wire.DecodeError{Detail: fmt.Sprintf("system.multicall returned %d results for %d calls", len(results), len(calls))}
	}
	return results, err
}

func (s *scheduler) readRows(ctx context.Context, request rpc.RowRequest, yield rpc.RowFunc) error {
	defer s.addBusy(time.Now())
	_, err := s.client.ReadRows(ctx, request, yield)
	return err
}

func (s *scheduler) setupActive(ctx context.Context) error {
	calls := []rpc.Call{rpc.ViewAdd(activeView), rpc.ViewFilter(activeView, activeFilter)}
	results, err := s.batch(ctx, calls, nil)
	if err == nil && results[1].Fault != nil {
		err = results[1].Fault
	}
	// The view may exist when reconnecting to the same daemon.
	s.active = err == nil
	return s.soft("T1 setup", err)
}

var (
	fullRequest   = downloadRequest("main", slimFields...)
	activeRequest = downloadRequest(activeView, slimFields...)
	staticRequest = downloadRequest("main", staticFields...)
	swarmRequest  = downloadRequest("main", rpc.DownloadHash, rpc.DownloadTrackerScrape)
	globalCalls   = []rpc.Call{
		rpc.ThrottleDownRate(), rpc.ThrottleUpRate(), rpc.ThrottleDownLimit(), rpc.ThrottleUpLimit(),
		rpc.ThrottleDownTotal(), rpc.ThrottleUpTotal(), {Method: "network.listen.port"},
		{Method: "dht.statistics"}, {Method: "protocol.pex"}, {Method: "directory.default"},
	}
)

func downloadRequest(view string, fields ...rpc.DownloadField) rpc.RowRequest {
	request, err := rpc.DownloadMulticall(view, fields...)
	if err != nil {
		panic(err) // Requests here are built from the static field catalog.
	}
	return request
}

func (s *scheduler) pollFull(ctx context.Context) error {
	rows, err := s.fetchFull(ctx)
	if err == nil {
		s.engine.applySlim(rows, Full)
	}
	return err
}

func (s *scheduler) fetchFull(ctx context.Context) ([]SlimRow, error) {
	rows := make([]SlimRow, 0, s.engine.count())
	err := s.readRows(ctx, fullRequest, func(cells []rpc.Cell) error {
		rows = append(rows, slimFromCells(cells))
		return nil
	})
	return rows, err
}

func (s *scheduler) pollActive(ctx context.Context) error {
	var rows []SlimRow
	calls := []rpc.Call{rpc.ViewFilterAll(activeView), activeRequest.Call()}
	sink := activeRequest.RowSink(func(cells []rpc.Cell) error {
		rows = append(rows, slimFromCells(cells))
		return nil
	})
	results, err := s.batch(ctx, calls, map[int]rpc.RowFunc{1: sink})
	if err != nil {
		return err
	}
	for _, result := range results {
		if result.Fault != nil {
			return result.Fault
		}
	}
	s.engine.applySlim(rows, Active)
	return nil
}

func (s *scheduler) pollStatic(ctx context.Context, all bool) error {
	var needed map[string]struct{}
	capacity := s.engine.count()
	if !all {
		s.engine.mu.RLock()
		hashes := s.engine.store.NeedsStatic()
		s.engine.mu.RUnlock()
		capacity = len(hashes)
		needed = make(map[string]struct{}, capacity)
		for _, hash := range hashes {
			needed[hash] = struct{}{}
		}
	}
	rows, err := s.fetchStatic(ctx, capacity, needed)
	if err != nil {
		return err
	}
	s.engine.mu.Lock()
	delta := s.engine.store.ApplyStatic(rows)
	s.engine.mu.Unlock()
	s.engine.publishDelta(delta)
	return nil
}

func (s *scheduler) fetchStatic(ctx context.Context, capacity int, needed map[string]struct{}) ([]StaticRow, error) {
	rows := make([]StaticRow, 0, capacity)
	err := s.readRows(ctx, staticRequest, func(cells []rpc.Cell) error {
		if _, ok := needed[rowHash(textAt(cells, 0))]; needed == nil || ok {
			rows = append(rows, staticFromCells(cells))
		}
		return nil
	})
	return rows, err
}

func (s *scheduler) pollSwarm(ctx context.Context) error {
	rows := make([]SwarmRow, 0, s.engine.count())
	err := s.readRows(ctx, swarmRequest, func(cells []rpc.Cell) error {
		rows = append(rows, SwarmRow{Hash: rowHash(textAt(cells, 0)), Scrape: textAt(cells, 1)})
		return nil
	})
	if err != nil {
		return err
	}
	s.engine.mu.Lock()
	delta := s.engine.store.ApplySwarm(rows)
	s.engine.mu.Unlock()
	s.engine.publishDelta(delta)
	return nil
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

func downloadCalls(hash string, fields []rpc.DownloadField) []rpc.Call {
	calls := make([]rpc.Call, 0, len(fields))
	for _, field := range fields {
		call, err := rpc.DownloadGet(hash, field)
		if err != nil {
			panic(err) // Callers pass fields from the static field catalog.
		}
		calls = append(calls, call)
	}
	return calls
}

func (s *scheduler) pollVisible(ctx context.Context, hashes []string) error {
	if len(hashes) == 0 {
		return nil
	}
	fields := slimFields[1:]
	calls := make([]rpc.Call, 0, len(hashes)*len(fields))
	for _, hash := range hashes {
		calls = append(calls, downloadCalls(hash, fields)...)
	}
	results, err := s.batch(ctx, calls, nil)
	if err != nil {
		return err
	}
	rows := make([]SlimRow, 0, len(hashes))
	cells := make([]rpc.Cell, len(slimFields))
	i := 0
	for chunk := range slices.Chunk(results, len(fields)) {
		cells[0] = wire.Text(hashes[i])
		i++
		valid := true
		for j, result := range chunk {
			if result.Fault != nil {
				valid = false // A removed torrent will disappear at the next T2.
				break
			}
			cell, ok := resultCell(result.Value)
			if !ok || isInt(cell) != (fields[j].Field().Kind == rpc.FieldInt) {
				return &wire.DecodeError{Detail: "unexpected value for " + fields[j].Field().Method}
			}
			cells[j+1] = cell
		}
		if valid {
			rows = append(rows, slimFromCells(cells))
		}
	}
	s.engine.applySlim(rows, Subset)
	return nil
}

func isInt(cell rpc.Cell) bool {
	_, integer := cell.Int()
	return integer
}

func resultCell(value any) (rpc.Cell, bool) {
	switch value := value.(type) {
	case int64:
		return wire.Integer(value), true
	case bool:
		if value {
			return wire.Integer(1), true
		}
		return wire.Integer(0), true
	case string:
		return wire.Text(value), true
	default:
		return rpc.Cell{}, false
	}
}

func (s *scheduler) pollGlobal(ctx context.Context) error {
	results, err := s.batch(ctx, globalCalls, nil)
	if err != nil {
		return err
	}
	integer := func(i int) int64 {
		cell, _ := resultCell(results[i].Value)
		n, _ := cell.Int()
		return n
	}
	bytes := func(i int) uint64 { return uint64(max(0, integer(i))) }
	stats := GlobalStats{
		DownRate: bytes(0), UpRate: bytes(1), DownLimit: bytes(2), UpLimit: bytes(3),
		DownTotal: bytes(4), UpTotal: bytes(5), ListenPort: integer(6),
	}
	if dht, ok := results[7].Value.(map[string]any); ok {
		if nodes, ok := dht["nodes"].(int64); ok {
			stats.DHTNodes = &nodes
		}
	}
	if cell, ok := resultCell(results[8].Value); ok {
		if n, ok := cell.Int(); ok {
			pex := n != 0
			stats.PEX = &pex
		}
	}
	stats.DefaultDirectory, _ = results[9].Value.(string)
	s.engine.mu.Lock()
	s.engine.globals = stats
	s.engine.mu.Unlock()
	copy := copyGlobal(stats)
	s.engine.emit(Update{Global: &copy})
	return nil
}

func (s *scheduler) pollDetail(ctx context.Context, focus Focus) error {
	detail := Detail{Focus: focus}
	if focus.Tab == General {
		announces, err := rpc.TrackerMulticall(focus.Hash, rpc.TrackerActivityTimeNext)
		if err != nil {
			return err
		}
		calls := append(downloadCalls(focus.Hash, generalFields), announces.Call())
		sink := announces.RowSink(func(cells []rpc.Cell) error {
			if next := intAt(cells, 0); next > 0 && (detail.NextAnnounce == 0 || next < detail.NextAnnounce) {
				detail.NextAnnounce = next
			}
			return nil
		})
		results, err := s.batch(ctx, calls, map[int]rpc.RowFunc{len(generalFields): sink})
		if err != nil {
			return err
		}
		detail.Fields = results[:len(generalFields)]
	} else {
		request, err := detailRequest(focus)
		if err != nil {
			return err
		}
		err = s.readRows(ctx, request, func(cells []rpc.Cell) error {
			detail.Rows = append(detail.Rows, slices.Clone(cells))
			return nil
		})
		if err != nil {
			return err
		}
	}
	s.engine.emit(Update{Detail: &detail})
	return nil
}

func detailRequest(focus Focus) (rpc.RowRequest, error) {
	switch focus.Tab {
	case PeerDetails:
		return rpc.PeerMulticall(focus.Hash, rpc.PeerFields()...)
	case FileDetails:
		return rpc.FileMulticall(focus.Hash, rpc.FilePath, rpc.FileSizeBytes, rpc.FileSizeChunks, rpc.FileCompletedChunks, rpc.FilePriority)
	case TrackerDetails:
		return rpc.TrackerMulticall(focus.Hash, rpc.TrackerFields()...)
	default:
		return rpc.RowRequest{}, fmt.Errorf("unknown detail tab %d", focus.Tab)
	}
}
