// Package engine maintains the web console's live view of one rtorrent daemon.
package engine

import (
	"crypto/rand"
	"iter"
	"math"
	"strconv"
	"strings"
	"time"
)

type ID uint32

type Mask uint32

const (
	Rates Mask = 1 << iota
	Progress
	FlagsChanged
	Peers
	Uploaded
	Message
	Name
	Size
	Label
	Tracker
	Directory
	Dates
	Queue
	Priority
	StatusChanged
	ETAChanged
	SwarmChanged
	TagsChanged
	LimitsChanged
)

const AllFields = Rates | Progress | FlagsChanged | Peers | Uploaded | Message |
	Name | Size | Label | Tracker | Directory | Dates | Queue | Priority | StatusChanged | ETAChanged | SwarmChanged | TagsChanged | LimitsChanged

type IDMask struct {
	ID   ID
	Hash string
	Mask Mask
}

type Delta struct {
	Added   []IDMask
	Removed []IDMask
	Changed []IDMask
	events  []Event
}

func (d Delta) Empty() bool { return len(d.Added)+len(d.Removed)+len(d.Changed) == 0 }

type Scope uint8

const (
	Full   Scope = iota // An authoritative list, including additions and removals.
	Active              // Partial list, with rates cleared for torrents that left it.
	Subset              // Partial list, with omitted torrents left alone.
)

type Flags uint16

const (
	Started Flags = 1 << iota
	Open
	Transferring
	Complete
	Hashing
	Queued
	PausedByUs
	Forced
	MultiFile
	Private
	HasStatic
	Optimistic
)

const slimFlags = Started | Open | Transferring | Complete | Hashing | Queued | PausedByUs | Forced

func (f Flags) Has(mask Flags) bool { return f&mask == mask }

type OptionalUint32 struct {
	Value uint32
	Valid bool
}

func (n OptionalUint32) MarshalJSON() ([]byte, error) {
	if !n.Valid {
		return []byte("null"), nil
	}
	return strconv.AppendUint(nil, uint64(n.Value), 10), nil
}

// SlimRow carries one row from T0, T1, or T2. Peers and seeds use signed
// values on the wire and are clamped to the store's unsigned range.
type SlimRow struct {
	Hash      string
	Flags     Flags
	DownRate  uint64
	UpRate    uint64
	Completed uint64
	UpTotal   uint64
	Peers     int64
	Seeds     int64
	Message   string
}

// StaticRow carries one row from T3.
type StaticRow struct {
	Hash, Name, Label, Directory, TrackerHost, TrackerURLs, Throttle string
	// Tags is the canonical stored list: sorted, comma-separated (E29.2).
	Tags string
	// Limits is the torrent's share limits as stored, a JSON object or "" (E31.1).
	Limits                                    string
	Size                                      uint64
	AddedAt, CreatedAt, StartedAt, FinishedAt int64
	ChunkSize, SizeChunks, Files              uint32
	Priority                                  uint8
	QueuePosition                             OptionalUint32
	Flags                                     Flags
}

// Torrent is a read-only copy of one live row.
type Torrent struct {
	ID ID
	StaticRow
	Derived
	DownRate, UpRate, Completed, UpTotal uint64
	Peers, Seeds                         uint32
	Message                              string
}

// Store uses stable dense slots and columnar hot data. Its owner serializes
// reads and writes. A new store starts a new epoch.
type Store struct {
	epoch         string
	index         map[string]ID
	free          []ID
	seen          []uint64
	generation    uint64
	lastActive    []ID
	nextActive    []ID
	strings       internPool
	pendingStatic int
	stallPending  map[ID]time.Time
	aggregate     Aggregates
	unconfirmed   map[ID]eventBefore
	queueRevision uint64

	static    []StaticRow
	flags     []Flags
	downRates []uint64
	upRates   []uint64
	completed []uint64
	upTotals  []uint64
	sizes     []uint64
	peers     []uint32
	seeds     []uint32
	messages  []string
	derived   []derivedRow
}

func NewStore(capacity int) *Store {
	capacity = max(0, capacity)
	return &Store{
		epoch:        rand.Text(),
		index:        make(map[string]ID, capacity),
		seen:         make([]uint64, 0, capacity),
		strings:      make(internPool),
		stallPending: make(map[ID]time.Time),
		unconfirmed:  make(map[ID]eventBefore),
		aggregate:    Aggregates{ByLabel: make(map[string]LabelTotals), ByTracker: make(map[string]uint32)},
		static:       make([]StaticRow, 0, capacity),
		flags:        make([]Flags, 0, capacity),
		downRates:    make([]uint64, 0, capacity),
		upRates:      make([]uint64, 0, capacity),
		completed:    make([]uint64, 0, capacity),
		upTotals:     make([]uint64, 0, capacity),
		sizes:        make([]uint64, 0, capacity),
		peers:        make([]uint32, 0, capacity),
		seeds:        make([]uint32, 0, capacity),
		messages:     make([]string, 0, capacity),
		derived:      make([]derivedRow, 0, capacity),
	}
}

func (s *Store) Epoch() string { return s.epoch }
func (s *Store) Len() int      { return len(s.index) }

func (s *Store) ID(hash string) (ID, bool) {
	id, ok := s.index[hash]
	return id, ok
}

func (s *Store) Get(id ID) (Torrent, bool) {
	if int(id) >= len(s.static) || s.static[id].Hash == "" {
		return Torrent{}, false
	}
	static := s.static[id]
	static.Flags = s.flags[id]
	static.Size = s.sizes[id]
	return Torrent{
		ID: id, StaticRow: static, Derived: s.derived[id].Derived, DownRate: s.downRates[id], UpRate: s.upRates[id],
		Completed: s.completed[id], UpTotal: s.upTotals[id], Peers: s.peers[id],
		Seeds: s.seeds[id], Message: s.messages[id],
	}, true
}

func (s *Store) Rows() iter.Seq[Torrent] {
	return func(yield func(Torrent) bool) {
		for i := range s.static {
			if row, ok := s.Get(ID(i)); ok && !yield(row) {
				return
			}
		}
	}
}

func (s *Store) NeedsStatic() []string {
	var hashes []string
	for i, row := range s.static {
		if row.Hash != "" && !s.flags[i].Has(HasStatic) {
			hashes = append(hashes, row.Hash)
		}
	}
	return hashes
}

func (s *Store) add(hash string) ID {
	var id ID
	if n := len(s.free); n != 0 {
		id, s.free = s.free[n-1], s.free[:n-1]
	} else {
		id = ID(len(s.static))
		s.static = append(s.static, StaticRow{})
		s.flags = append(s.flags, 0)
		s.seen = append(s.seen, 0)
		s.downRates = append(s.downRates, 0)
		s.upRates = append(s.upRates, 0)
		s.completed = append(s.completed, 0)
		s.upTotals = append(s.upTotals, 0)
		s.sizes = append(s.sizes, 0)
		s.peers = append(s.peers, 0)
		s.seeds = append(s.seeds, 0)
		s.messages = append(s.messages, "")
		s.derived = append(s.derived, derivedRow{})
	}
	s.static[id] = StaticRow{Hash: hash, Name: hash, Priority: 2}
	s.index[hash] = id
	s.pendingStatic++
	s.queueRevision++
	return id
}

func (s *Store) remove(id ID) {
	s.aggregate.update(s.aggregateRow(id), aggregateRow{})
	delete(s.stallPending, id)
	delete(s.unconfirmed, id)
	s.queueRevision++
	row := s.static[id]
	for _, text := range []string{row.Label, row.Directory, row.TrackerHost, row.TrackerURLs, row.Throttle, row.Tags, row.Limits, s.messages[id]} {
		s.strings.release(text)
	}
	delete(s.index, row.Hash)
	if !s.flags[id].Has(HasStatic) {
		s.pendingStatic--
	}
	s.static[id] = StaticRow{}
	s.flags[id] = 0
	s.seen[id] = 0
	s.downRates[id], s.upRates[id] = 0, 0
	s.completed[id], s.upTotals[id], s.sizes[id] = 0, 0, 0
	s.peers[id], s.seeds[id], s.messages[id] = 0, 0, ""
	s.derived[id] = derivedRow{}
	s.free = append(s.free, id)
}

// ApplySlim applies only complete, successfully decoded RPC results.
func (s *Store) ApplySlim(rows []SlimRow, scope Scope) Delta {
	return s.applySlimAt(rows, scope, time.Now())
}

func (s *Store) applySlimAt(rows []SlimRow, scope Scope, now time.Time) Delta {
	var delta Delta
	s.generation++
	generation := s.generation
	s.nextActive = s.nextActive[:0]
	for _, row := range rows {
		if row.Hash == "" {
			continue
		}
		id, known := s.index[row.Hash]
		if !known {
			if scope != Full {
				continue
			}
			id = s.add(row.Hash)
		}
		// The daemon returns one row per hash. Ignore duplicate rows so a
		// malformed poll still emits at most one change per slot.
		if s.seen[id] == generation {
			continue
		}
		s.seen[id] = generation
		if scope == Active {
			s.nextActive = append(s.nextActive, id)
		}
		var before aggregateRow
		prior := s.eventBefore(id)
		if known {
			before = s.aggregateRow(id)
			if prior.flags.Has(Optimistic) {
				prior = s.unconfirmed[id]
				delete(s.unconfirmed, id)
			}
		}
		mask := s.applySlim(id, row) | s.sampleDerived(id, row.DownRate, now)
		if mask&(FlagsChanged|Message|Peers|Rates) != 0 {
			mask |= s.deriveStatus(id, now)
		}
		if !known {
			s.aggregate.update(before, s.aggregateRow(id))
			delta.Added = append(delta.Added, IDMask{id, row.Hash, AllFields})
			delta.events = append(delta.events, Event{At: now, Kind: EventAdded, Level: Info, Hash: row.Hash, Message: "Torrent added"})
		} else if mask != 0 {
			s.aggregate.update(before, s.aggregateRow(id))
			s.noteChanges(&delta, id, prior, mask, now)
			delta.Changed = append(delta.Changed, IDMask{id, row.Hash, mask})
		}
	}
	switch scope {
	case Full:
		for i, row := range s.static {
			if row.Hash != "" && s.seen[i] != generation {
				id := ID(i)
				delta.Removed = append(delta.Removed, IDMask{id, row.Hash, AllFields})
				delta.events = append(delta.events, Event{At: now, Kind: EventRemoved, Level: Info, Hash: row.Hash, Message: "Torrent removed"})
				s.remove(id)
			}
		}
		kept := s.lastActive[:0]
		for _, id := range s.lastActive {
			if s.seen[id] == generation {
				kept = append(kept, id)
			}
		}
		s.lastActive = kept
	case Active:
		for _, id := range s.lastActive {
			if s.seen[id] == generation || s.static[id].Hash == "" {
				continue
			}
			before := s.aggregateRow(id)
			prior := s.eventBefore(id)
			var mask Mask
			if s.downRates[id] != 0 || s.upRates[id] != 0 {
				s.downRates[id], s.upRates[id] = 0, 0
				mask |= Rates
			}
			mask |= change(&s.flags[id], s.flags[id]&^Hashing, FlagsChanged)
			if mask != 0 {
				mask |= s.deriveStatus(id, now)
				s.aggregate.update(before, s.aggregateRow(id))
				if !prior.flags.Has(Optimistic) {
					s.noteChanges(&delta, id, prior, mask, now)
				}
				delta.Changed = append(delta.Changed, IDMask{id, s.static[id].Hash, mask})
			}
		}
		s.lastActive, s.nextActive = s.nextActive, s.lastActive
	}
	return delta
}

func (s *Store) applySlim(id ID, row SlimRow) Mask {
	flags := s.flags[id]&^(slimFlags|Optimistic) | row.Flags&slimFlags
	var mask Mask
	if flags.Has(Open) {
		mask |= change(&s.completed[id], row.Completed, Progress)
	} else {
		flags = flags&^Complete | s.flags[id]&Complete
	}
	mask |= change(&s.flags[id], flags, FlagsChanged)
	mask |= change(&s.downRates[id], row.DownRate, Rates)
	mask |= change(&s.upRates[id], row.UpRate, Rates)
	mask |= change(&s.upTotals[id], row.UpTotal, Uploaded)
	mask |= change(&s.peers[id], clampCount(row.Peers), Peers)
	mask |= change(&s.seeds[id], clampCount(row.Seeds), Peers)
	if s.messages[id] != row.Message {
		s.messages[id] = s.strings.replace(s.messages[id], row.Message)
		mask |= Message
	}
	return mask
}

func (s *Store) ApplyStatic(rows []StaticRow) Delta {
	return s.applyStaticAt(rows, time.Now())
}

func (s *Store) applyStaticAt(rows []StaticRow, now time.Time) Delta {
	var delta Delta
	for _, row := range rows {
		id, ok := s.index[row.Hash]
		if !ok {
			continue
		}
		old := &s.static[id]
		before := s.aggregateRow(id)
		prior := s.eventBefore(id)
		if !s.flags[id].Has(HasStatic) {
			s.pendingStatic--
		}
		mask := s.applyStatic(id, old, row)
		if mask != 0 {
			if mask&Queue != 0 {
				s.queueRevision++
			}
			mask |= s.deriveStatus(id, now)
			s.aggregate.update(before, s.aggregateRow(id))
			if !prior.flags.Has(Optimistic) {
				s.noteChanges(&delta, id, prior, mask, now)
			}
			delta.Changed = append(delta.Changed, IDMask{id, row.Hash, mask})
		}
	}
	return delta
}

func (s *Store) applyStatic(id ID, old *StaticRow, row StaticRow) Mask {
	mask := change(&old.Name, row.Name, Name)
	mask |= change(&s.sizes[id], row.Size, Size)
	mask |= s.setText(&old.Label, row.Label, Label)
	mask |= s.setText(&old.Tags, row.Tags, TagsChanged)
	mask |= s.setText(&old.Limits, row.Limits, LimitsChanged)
	mask |= s.setText(&old.TrackerHost, trackerDomain(row.TrackerHost), Tracker)
	mask |= s.setText(&old.TrackerURLs, row.TrackerURLs, Tracker)
	mask |= s.setText(&old.Directory, row.Directory, Directory)
	mask |= s.setText(&old.Throttle, row.Throttle, FlagsChanged)
	mask |= change(&old.Priority, row.Priority, Priority)
	mask |= change(&old.QueuePosition, row.QueuePosition, Queue)
	mask |= change(&old.AddedAt, row.AddedAt, Dates)
	mask |= change(&old.CreatedAt, row.CreatedAt, Dates)
	mask |= change(&old.StartedAt, row.StartedAt, Dates)
	mask |= change(&old.FinishedAt, row.FinishedAt, Dates)
	mask |= change(&old.ChunkSize, row.ChunkSize, Size)
	mask |= change(&old.SizeChunks, row.SizeChunks, Size)
	mask |= change(&old.Files, row.Files, Size)
	flags := s.flags[id]&^(MultiFile|Private) | row.Flags&(MultiFile|Private) | HasStatic
	if row.FinishedAt > 0 && flags&(Open|Complete) == 0 {
		flags |= Complete
		mask |= change(&s.completed[id], row.Size, Progress)
	}
	return mask | change(&s.flags[id], flags, FlagsChanged)
}

func change[T comparable](dst *T, value T, mask Mask) Mask {
	if *dst == value {
		return 0
	}
	*dst = value
	return mask
}

func clampCount(n int64) uint32 { return uint32(min(max(0, n), math.MaxUint32)) }

type internEntry struct {
	text string
	refs int
}

type internPool map[string]internEntry

func (s *Store) setText(dst *string, text string, mask Mask) Mask {
	if *dst == text {
		return 0
	}
	*dst = s.strings.replace(*dst, text)
	return mask
}

func (p internPool) replace(previous, text string) string {
	p.release(previous)
	if text == "" {
		return ""
	}
	entry, ok := p[text]
	if !ok {
		entry.text = strings.Clone(text)
	}
	entry.refs++
	p[entry.text] = entry
	return entry.text
}

func (p internPool) release(text string) {
	if text == "" {
		return
	}
	entry := p[text]
	if entry.refs == 1 {
		delete(p, text)
	} else {
		entry.refs--
		p[text] = entry
	}
}
