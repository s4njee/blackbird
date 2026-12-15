package engine

import (
	"cmp"
	"context"
	"errors"
	"math"
	"slices"
	"strconv"
	"time"

	"blackbird/web/internal/rpc"
)

const (
	queuePositionKey = "rstorrent.qpos"
	QueueWaitingKey  = "rstorrent.queued"
	queueChangeLimit = 100
)

type QueueConfig struct {
	Enabled                bool
	MaxDownloads, MaxSeeds uint32 // Zero means unlimited.
	SlowKiB, SlowMinutes   uint32 // Zero rate threshold disables the slow rule.
}

func DefaultQueueConfig() QueueConfig {
	return QueueConfig{MaxDownloads: 5, SlowMinutes: 2}
}

// QueueLease is the grant observed by the queue lease coordinator. The engine
// consumes grants and never assumes ownership from queue settings alone.
type QueueLease struct {
	Owner     string
	ExpiresAt time.Time
}

func (l QueueLease) ownerAt(now time.Time) string {
	if now.Before(l.ExpiresAt) {
		return l.Owner
	}
	return ""
}

type QueueState struct {
	Config    QueueConfig
	Owner     string
	ExpiresAt time.Time
	Enforcing bool
}

func (e *Engine) SetQueue(config QueueConfig) {
	e.mu.Lock()
	e.queueConfig = config
	e.mu.Unlock()
	e.signal()
}

func (e *Engine) SetQueueLease(lease QueueLease) {
	e.setQueueLease(lease)
	e.signal()
}

func (e *Engine) setQueueLease(lease QueueLease) {
	e.mu.Lock()
	e.queueLease = lease
	e.mu.Unlock()
}

// QueueStarts reports whether ordinary start requests must go through a queue
// owner. Accept wait requests even while a lease is being acquired.
func (e *Engine) QueueStarts() bool {
	e.mu.RLock()
	defer e.mu.RUnlock()
	return e.queueStartsLocked(time.Now())
}

func (e *Engine) queueStartsLocked(now time.Time) bool {
	owner := e.queueLease.ownerAt(now)
	return e.queueConfig.Enabled || owner != "" && owner != e.config.QueueOwner
}

func (e *Engine) QueueState() QueueState {
	e.mu.RLock()
	defer e.mu.RUnlock()
	return e.queueState(time.Now())
}

func (e *Engine) queueState(now time.Time) QueueState {
	state := QueueState{Config: e.queueConfig, Owner: e.queueLease.ownerAt(now)}
	if state.Owner != "" {
		state.ExpiresAt = e.queueLease.ExpiresAt
		state.Enforcing = state.Config.Enabled && e.connection.Phase == Connected && state.Owner == e.config.QueueOwner
	}
	return state
}

func (e *Engine) canWriteQueue(config QueueConfig) bool {
	e.mu.RLock()
	defer e.mu.RUnlock()
	owner := e.queueLease.ownerAt(time.Now())
	return e.connection.Phase == Connected && owner != "" && owner == e.config.QueueOwner && e.queueConfig == config
}

type queueEntry struct {
	hash     string
	flags    Flags
	position OptionalUint32
	added    int64
	rate     uint64
}

func (e *Engine) queueEntries() (entries []queueEntry, revision uint64, ready bool) {
	e.mu.RLock()
	defer e.mu.RUnlock()
	store := e.store
	entries = make([]queueEntry, 0, store.Len())
	for slot, row := range store.static {
		if row.Hash == "" {
			continue
		}
		flags := store.flags[slot]
		rate := store.downRates[slot]
		if flags.Has(Complete) {
			rate = store.upRates[slot]
		}
		entries = append(entries, queueEntry{row.Hash, flags, row.QueuePosition, row.AddedAt, rate})
	}
	return entries, store.queueRevision, store.pendingStatic == 0
}

type queueRunner struct {
	state                       QueueState
	revision                    uint64
	repaired                    bool
	wasOn                       bool
	slowSince                   map[string]time.Time
	starting                    map[string]struct{}
	nextLease                   time.Time
	leaseWanted, leaseInstalled bool
	needsFresh                  bool
}

type queuePosition struct {
	hash     string
	position uint32
}

func queueRank(position OptionalUint32) uint32 {
	if position.Valid {
		return position.Value
	}
	return math.MaxUint32
}

func repairQueuePositions(entries []queueEntry) []queuePosition {
	slices.SortFunc(entries, func(a, b queueEntry) int {
		if result := cmp.Compare(queueRank(a.position), queueRank(b.position)); result != 0 {
			return result
		}
		if result := cmp.Compare(a.added, b.added); result != 0 {
			return result
		}
		return cmp.Compare(a.hash, b.hash)
	})
	var changes []queuePosition
	for i := range entries {
		want := OptionalUint32{Value: uint32(i + 1), Valid: true}
		if entries[i].position != want {
			changes = append(changes, queuePosition{entries[i].hash, want.Value})
			entries[i].position = want
		}
	}
	return changes
}

func (q *queueRunner) decide(entries []queueEntry, config QueueConfig, now time.Time) (start, hold []string) {
	if q.slowSince == nil {
		q.slowSince = make(map[string]time.Time)
	}
	threshold := uint64(config.SlowKiB) * 1024
	slowAfter := uint64(config.SlowMinutes) * 60
	slices.SortFunc(entries, func(a, b queueEntry) int {
		if result := cmp.Compare(queueRank(a.position), queueRank(b.position)); result != 0 {
			return result
		}
		return cmp.Compare(a.hash, b.hash)
	})
	slots := [2]uint32{config.MaxDownloads, config.MaxSeeds}
	for i := range slots {
		if slots[i] == 0 {
			slots[i] = math.MaxUint32
		}
	}
	for _, entry := range entries {
		running := q.running(entry.hash, entry.flags)
		if !running || entry.flags.Has(Transferring) {
			delete(q.starting, entry.hash)
		}
		if entry.flags.Has(Forced) || !running && !entry.flags.Has(Queued) {
			delete(q.slowSince, entry.hash)
			continue
		}
		if running && threshold != 0 && entry.rate < threshold {
			since, exists := q.slowSince[entry.hash]
			if !exists {
				since = now
				q.slowSince[entry.hash] = now
			}
			if uint64(max(0, now.Sub(since)/time.Second)) >= slowAfter {
				continue
			}
		} else {
			delete(q.slowSince, entry.hash)
		}
		group := 0
		if entry.flags.Has(Complete) {
			group = 1
		}
		switch {
		case slots[group] != 0:
			slots[group]--
			if !running {
				start = append(start, entry.hash)
			}
		case running:
			hold = append(hold, entry.hash)
		}
	}
	return start, hold
}

func (q *queueRunner) running(hash string, flags Flags) bool {
	// d.state stays set on external pauses. Count active and checking
	// torrents, plus our admitted starts that have not reported activity yet.
	_, reserved := q.starting[hash]
	return flags.Has(Started) && !flags.Has(PausedByUs) &&
		(flags&(Transferring|Hashing) != 0 || reserved)
}

func (s *scheduler) runQueue(ctx context.Context, now time.Time) error {
	defer s.tier("Queue")()
	state := s.engine.QueueState()
	if state != s.queue.state {
		s.queue.state = state
		s.engine.emit(Update{Queue: &state})
	}
	owned := state.Owner != "" && state.Owner == s.engine.config.QueueOwner
	if !owned {
		s.queue.wasOn, s.queue.repaired = false, false
		clear(s.queue.slowSince)
		clear(s.queue.starting)
		return nil
	}
	config := state.Config
	if !config.Enabled && !s.queue.wasOn {
		return nil
	}
	entries, revision, ready := s.engine.queueEntries()
	mode := s.engine.TransferMode(now)
	filter := func(entries []queueEntry) []queueEntry {
		return slices.DeleteFunc(entries, func(entry queueEntry) bool { return mode.Blocks(entry.flags.Has(Complete)) })
	}
	if !config.Enabled {
		blockedWaiters := slices.ContainsFunc(entries, func(e queueEntry) bool {
			return e.flags.Has(Queued) && mode.Blocks(e.flags.Has(Complete))
		})
		allowed := filter(entries)
		if blockedWaiters && !slices.ContainsFunc(allowed, func(e queueEntry) bool { return e.flags.Has(Queued) }) {
			return nil
		}
		return s.releaseQueue(ctx, config, allowed)
	}
	s.queue.wasOn = true
	if s.queue.needsFresh {
		if err := s.pollFull(ctx); err != nil {
			return err
		}
		s.queue.needsFresh = false
		entries, revision, ready = s.engine.queueEntries()
	}
	if !ready {
		return nil
	}
	if !s.queue.repaired || s.queue.revision != revision {
		s.queue.repaired = false
		s.forgetMissingQueueEntries()
		changes := repairQueuePositions(entries)
		if err := s.writeQueuePositions(ctx, config, changes); err != nil {
			return queueWriteError(err)
		}
		s.queue.repaired, s.queue.revision = true, revision
	}
	start, hold := s.queue.decide(filter(entries), config, now)
	return queueWriteError(s.applyQueueDecision(ctx, config, start, hold))
}

func (s *scheduler) forgetMissingQueueEntries() {
	s.engine.mu.RLock()
	defer s.engine.mu.RUnlock()
	for hash := range s.queue.slowSince {
		if _, ok := s.engine.store.ID(hash); !ok {
			delete(s.queue.slowSince, hash)
		}
	}
	for hash := range s.queue.starting {
		if _, ok := s.engine.store.ID(hash); !ok {
			delete(s.queue.starting, hash)
		}
	}
}

func (s *scheduler) releaseQueue(ctx context.Context, config QueueConfig, entries []queueEntry) error {
	s.queue.repaired = false
	clear(s.queue.slowSince)
	var start []string
	for _, entry := range entries {
		if entry.flags.Has(Queued) {
			start = append(start, entry.hash)
		}
	}
	if len(start) == 0 {
		s.queue.wasOn = false
		return s.relinquishQueueLease(ctx)
	}
	return queueWriteError(s.applyQueueDecision(ctx, config, start, nil))
}

var errQueueLeaseChanged = errors.New("queue lease or settings changed before write")

func queueWriteError(err error) error {
	if errors.Is(err, errQueueLeaseChanged) {
		return nil
	}
	return err
}

func (s *scheduler) writeQueue(ctx context.Context, config QueueConfig, calls []rpc.Call) ([]rpc.Result, error) {
	results := make([]rpc.Result, 0, len(calls))
	for chunk := range slices.Chunk(calls, rpc.MaxBulkBatch) {
		if !s.engine.canWriteQueue(config) {
			return results, errQueueLeaseChanged
		}
		replies, err := s.systemBatch(ctx, chunk)
		if err != nil {
			return results, err
		}
		results = append(results, replies...)
	}
	return results, nil
}

func (s *scheduler) writeQueuePositions(ctx context.Context, config QueueConfig, positions []queuePosition) error {
	calls := make([]rpc.Call, 0, len(positions))
	for _, change := range positions {
		calls = append(calls, rpc.DownloadCustomSet(change.hash, queuePositionKey, strconv.FormatUint(uint64(change.position), 10)))
	}
	replies, err := s.writeQueue(ctx, config, calls)
	var delta Delta
	s.engine.mu.Lock()
	for i, reply := range replies {
		if reply.Fault != nil {
			if err == nil {
				err = reply.Fault
			}
			continue
		}
		position := positions[i]
		if id, ok := s.engine.store.ID(position.hash); ok {
			value := OptionalUint32{Value: position.position, Valid: true}
			if mask := change(&s.engine.store.static[id].QueuePosition, value, Queue); mask != 0 {
				delta.Changed = append(delta.Changed, IDMask{id, position.hash, mask})
			}
		}
	}
	s.engine.mu.Unlock()
	s.engine.publishDelta(delta)
	return err
}

func (s *scheduler) applyQueueDecision(ctx context.Context, config QueueConfig, start, hold []string) error {
	start, hold = start[:min(len(start), queueChangeLimit)], hold[:min(len(hold), queueChangeLimit)]
	if len(hold)+len(start) == 0 {
		return nil
	}
	// Don't spend a slot from a stop until the daemon confirms it. Likewise,
	// reconcile any start whose reply was lost before admitting more work.
	s.queue.needsFresh = true
	calls := make([]rpc.Call, 0, max(2*len(hold), len(start)))
	for _, hash := range hold {
		calls = append(calls, rpc.DownloadCustomSet(hash, queuedKey, "1"), rpc.Call{Method: "d.stop", Params: []any{hash}})
	}
	if len(hold) != 0 {
		replies, err := s.writeQueue(ctx, config, calls)
		s.markReconcile(hold)
		return queueResultError(replies, err)
	}
	for _, hash := range start {
		calls = append(calls, rpc.Call{Method: "d.start", Params: []any{hash}})
		if s.queue.starting == nil {
			s.queue.starting = make(map[string]struct{})
		}
		s.queue.starting[hash] = struct{}{}
	}
	replies, err := s.writeQueue(ctx, config, calls)
	s.markReconcile(start)
	// Keep failed or unconfirmed starts eligible. Clear the waiting flag
	// only for confirmed starts, so a transient fault cannot strand a row.
	clears := make([]rpc.Call, 0, len(replies))
	for i, reply := range replies {
		if reply.Fault == nil {
			clears = append(clears, rpc.DownloadCustomSet(start[i], queuedKey, ""))
		} else {
			delete(s.queue.starting, start[i])
		}
	}
	if err != nil {
		return err
	}
	confirmed, clearErr := s.writeQueue(ctx, config, clears)
	return errors.Join(queueResultError(replies, nil), queueResultError(confirmed, clearErr))
}

func queueResultError(replies []rpc.Result, err error) error {
	if err != nil {
		return err
	}
	for _, reply := range replies {
		if reply.Fault != nil {
			return reply.Fault
		}
	}
	return nil
}
