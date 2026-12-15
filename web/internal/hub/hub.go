// Package hub fans the engine's live model out to browsers over the
// WebSocket protocol in web/protocol: one snapshot per connection, then at
// most one shared delta and one global frame per second.
package hub

import (
	"encoding/json"
	"log/slog"
	"maps"
	"slices"
	"sync"
	"sync/atomic"
	"time"

	"blackbird/web/internal/detail"
	"blackbird/web/internal/engine"
	"blackbird/web/internal/rpc"
	"blackbird/web/protocol"
)

// Source is the engine as the hub uses it.
type Source interface {
	Epoch() string
	Snapshot() engine.Snapshot
	Rows(ids []engine.ID) []engine.Torrent
	Torrent(hash string) (engine.Torrent, bool)
	RateHistory(hash string) []engine.RateSample
	SetInterest(browser string, interest engine.Interest)
	RemoveBrowser(browser string)
}

type Config struct {
	ServerVersion string
	// MaxBrowsers and MaxPerUser cap open connections. Zero means 100 and 20.
	MaxBrowsers, MaxPerUser int
	// QueueBytes is how much one browser may have waiting before its
	// deltas are dropped in favour of a fresh snapshot. Zero means 8 MiB.
	QueueBytes int
	// Interval is the delta and global cadence. Zero means one second.
	Interval time.Duration
	// Ping is the keep-alive period. Zero means 30 seconds.
	Ping time.Duration
	// Roots are the configured download roots, sent in hello.
	Roots []string
	// Metadata returns a torrent's .torrent details for the General tab
	// without blocking (internal/meta's Peek). Nil means none.
	Metadata func(hash string) detail.Metadata
	// ShareLimits returns a torrent's limits in force for the General tab;
	// it must not block.
	ShareLimits func(t engine.Torrent) *protocol.EffectiveShareLimits
	Logger      *slog.Logger
}

// Stats are counters for /metrics.
type Stats struct {
	Browsers      int
	Frames        map[string]uint64
	Bytes         uint64
	DroppedDeltas uint64
	Snapshots     uint64
}

type Hub struct {
	src Source
	cfg Config
	log *slog.Logger

	mu       sync.Mutex
	epoch    string
	seq      uint64
	dict     *dictionary
	changed  map[engine.ID]engine.Mask
	added    map[engine.ID]struct{}
	removed  map[engine.ID]struct{}
	global   engine.GlobalStats
	conn     engine.ConnectionState
	queue    engine.QueueState
	alt      bool
	port     *protocol.PortStatus
	clients  map[*client]struct{}
	perUser  map[string]int
	details  map[engine.Focus]cachedDetail
	snapshot *cachedSnapshot

	frames                         sync.Map // frame type → *atomic.Uint64
	bytes, dropped, snapshotsBuilt atomic.Uint64
	nextBrowser                    atomic.Uint64
}

type cachedDetail struct {
	detail engine.Detail
	at     time.Time
}

type cachedSnapshot struct {
	epoch string
	seq   uint64
	data  []byte
}

func New(src Source, cfg Config) *Hub {
	if cfg.MaxBrowsers == 0 {
		cfg.MaxBrowsers = 100
	}
	if cfg.MaxPerUser == 0 {
		cfg.MaxPerUser = 20
	}
	if cfg.QueueBytes == 0 {
		cfg.QueueBytes = 8 << 20
	}
	if cfg.Interval == 0 {
		cfg.Interval = time.Second
	}
	if cfg.Ping == 0 {
		cfg.Ping = 30 * time.Second
	}
	if cfg.Logger == nil {
		cfg.Logger = slog.New(slog.DiscardHandler)
	}
	h := &Hub{
		src: src, cfg: cfg, log: cfg.Logger, dict: newDictionary(),
		changed: map[engine.ID]engine.Mask{}, added: map[engine.ID]struct{}{}, removed: map[engine.ID]struct{}{},
		clients: map[*client]struct{}{}, perUser: map[string]int{}, details: map[engine.Focus]cachedDetail{},
	}
	h.epoch = src.Epoch()
	snapshot := src.Snapshot()
	h.global, h.conn, h.queue = snapshot.Global, snapshot.Connection, snapshot.Queue
	return h
}

// Handle receives engine updates (engine.Config.OnUpdate). It only records
// what changed; values are read when the next delta is built.
func (h *Hub) Handle(update engine.Update) {
	h.mu.Lock()
	for _, row := range update.Delta.Added {
		h.added[row.ID] = struct{}{}
	}
	for _, row := range update.Delta.Removed {
		h.removed[row.ID] = struct{}{}
		delete(h.changed, row.ID)
	}
	for _, row := range update.Delta.Changed {
		h.changed[row.ID] |= row.Mask
	}
	if update.Global != nil {
		h.global = *update.Global
	}
	if update.Connection != nil {
		h.conn = *update.Connection
	}
	if update.Queue != nil {
		h.queue = *update.Queue
	}
	if update.Detail != nil {
		h.details[update.Detail.Focus] = cachedDetail{*update.Detail, time.Now()}
		h.sendDetailLocked(*update.Detail, nil)
	}
	if event := update.Event; event != nil && event.Kind != engine.EventCommandAudit {
		frame := protocol.Event{T: "event", TS: uint64(max(0, event.At.Unix())), Level: string(event.Level), Hash: event.Hash, Message: event.Message}
		if data, ok := h.encode("event", frame); ok {
			for c := range h.clients {
				c.enqueue(kindEvent, data)
			}
		}
	}
	h.mu.Unlock()
}

// SetAltLimits reports whether alternative speed limits are on, for global frames.
// SetPortStatus updates the port check shown in global frames (E32.3).
func (h *Hub) SetPortStatus(status protocol.PortStatus) {
	h.mu.Lock()
	h.port = &status
	h.mu.Unlock()
}

func (h *Hub) PortStatus() *protocol.PortStatus {
	h.mu.Lock()
	defer h.mu.Unlock()
	if h.port == nil {
		return nil
	}
	copy := *h.port
	return &copy
}

func (h *Hub) SetAltLimits(on bool) {
	h.mu.Lock()
	h.alt = on
	h.mu.Unlock()
}

func (h *Hub) encode(kind string, value any) ([]byte, bool) {
	data, err := json.Marshal(value)
	if err != nil {
		h.log.Error("encode live frame", "type", kind, "error", err)
		return nil, false
	}
	return data, true
}

func (h *Hub) count(kind string, n int) {
	counter, _ := h.frames.LoadOrStore(kind, new(atomic.Uint64))
	counter.(*atomic.Uint64).Add(1)
	h.bytes.Add(uint64(n))
}

// Stats copies the counters.
func (h *Hub) Stats() Stats {
	h.mu.Lock()
	browsers := len(h.clients)
	h.mu.Unlock()
	frames := map[string]uint64{}
	h.frames.Range(func(key, value any) bool {
		frames[key.(string)] = value.(*atomic.Uint64).Load()
		return true
	})
	return Stats{Browsers: browsers, Frames: frames, Bytes: h.bytes.Load(), DroppedDeltas: h.dropped.Load(), Snapshots: h.snapshotsBuilt.Load()}
}

// Tick builds and fans out the delta and global frames. Run calls it once
// per interval; tests call it directly.
func (h *Hub) Tick(now time.Time) {
	h.mu.Lock()
	defer h.mu.Unlock()
	if epoch := h.src.Epoch(); epoch != h.epoch {
		h.resetEpochLocked(epoch)
	}
	if data, ok := h.deltaLocked(); ok {
		for c := range h.clients {
			c.enqueue(kindDelta, data)
		}
	}
	if data, ok := h.encode("global", h.globalLocked(now)); ok {
		for c := range h.clients {
			c.enqueue(kindGlobal, data)
		}
	}
	for focus, cached := range h.details {
		if now.Sub(cached.at) > 30*time.Second {
			delete(h.details, focus)
		}
	}
}

func (h *Hub) resetEpochLocked(epoch string) {
	h.epoch, h.seq, h.dict, h.snapshot = epoch, 0, newDictionary(), nil
	clear(h.changed)
	clear(h.added)
	clear(h.removed)
	clear(h.details)
	for c := range h.clients {
		c.resync()
	}
}

func (h *Hub) deltaLocked() ([]byte, bool) {
	if len(h.changed) == 0 && len(h.added) == 0 && len(h.removed) == 0 {
		return nil, false
	}
	// Rows added in this interval go out whole; their changes are implied.
	ids := slices.Collect(maps.Keys(h.added))
	for id := range h.changed {
		if _, isNew := h.added[id]; !isNew {
			ids = append(ids, id)
		}
	}
	slices.Sort(ids)
	rows := h.src.Rows(ids)
	present := make(map[engine.ID]engine.Torrent, len(rows))
	for _, row := range rows {
		present[row.ID] = row
	}

	removed := make([]uint32, 0, len(h.removed))
	for id := range h.removed {
		removed = append(removed, uint32(id))
	}
	var addedRows []engine.Torrent
	changed := make([][]any, 0, len(h.changed))
	for _, id := range ids {
		row, ok := present[id]
		if _, isNew := h.added[id]; isNew {
			if ok {
				addedRows = append(addedRows, row)
			} else if _, gone := h.removed[id]; !gone {
				removed = append(removed, uint32(id)) // added and removed within the interval
			}
			continue
		}
		if !ok {
			continue // removed meanwhile; the removal is in the next delta
		}
		cols := columnsFor(h.changed[id])
		if len(cols) == 0 {
			continue
		}
		run := make([]any, 0, 1+2*len(cols))
		run = append(run, uint32(id))
		for _, col := range cols {
			run = append(run, col, value(row, col, h.dict))
		}
		changed = append(changed, run)
	}
	slices.Sort(removed)
	addedJSON := encodeRows(addedRows, h.dict)
	clear(h.changed)
	clear(h.added)
	clear(h.removed)
	if len(removed) == 0 && len(addedRows) == 0 && len(changed) == 0 {
		return nil, false
	}
	h.seq++
	base, additions := h.dict.commit()
	return h.encode("delta", deltaJSON{
		T: "delta", Seq: h.seq, Added: addedJSON, Removed: removed, Changed: changed,
		Dict: additions, DictBase: base,
	})
}

func (h *Hub) globalLocked(now time.Time) protocol.Global {
	g := h.global
	data := protocol.GlobalData{
		Down: g.DownRate, Up: g.UpRate, DownLimit: g.DownLimit, UpLimit: g.UpLimit,
		AltLimits: h.alt, Downloaded: g.DownTotal, Uploaded: g.UpTotal, PortStatus: h.port,
		Connected: h.conn.Phase == engine.Connected,
	}
	if g.DHTNodes != nil {
		nodes := uint32(max(0, min(*g.DHTNodes, 1<<32-1)))
		data.DHTNodes = &nodes
	}
	if g.ListenPort > 0 && g.ListenPort < 65536 {
		port := uint16(g.ListenPort)
		data.Port = &port
	}
	if owner := h.queue.Owner; owner != "" {
		data.QueueLease = &owner
	}
	return protocol.Global{
		T:     "global",
		Point: protocol.HistoryPoint{TS: uint64(max(0, now.Unix())), Down: g.DownRate, Up: g.UpRate},
		Data:  data,
	}
}

// snapshotLocked returns the snapshot frame at the current sequence. It is
// cached until the next delta, since every client at that point gets the
// same one. Changes since the last delta are already in it and arrive
// again in the next delta, which clients apply idempotently.
func (h *Hub) snapshotLocked() ([]byte, bool) {
	if s := h.snapshot; s != nil && s.epoch == h.epoch && s.seq == h.seq {
		return s.data, true
	}
	snapshot := h.src.Snapshot()
	if snapshot.Epoch != h.epoch {
		h.resetEpochLocked(snapshot.Epoch)
	}
	slices.SortFunc(snapshot.Rows, func(a, b engine.Torrent) int { return int(a.ID) - int(b.ID) })
	rows := encodeRows(snapshot.Rows, h.dict)
	data, ok := h.encode("snapshot", snapshotJSON{T: "snapshot", Epoch: h.epoch, Seq: h.seq, rowsJSON: rows, Dict: h.dict.all()})
	if ok {
		h.snapshot = &cachedSnapshot{h.epoch, h.seq, data}
		h.snapshotsBuilt.Add(1)
	}
	return data, ok
}

func (h *Hub) helloLocked(user protocol.User) ([]byte, bool) {
	hello := protocol.Hello{
		T: "hello", Version: protocol.Version, ServerVersion: h.cfg.ServerVersion,
		Epoch: h.epoch, Columns: protocol.Columns, User: user, Roots: h.cfg.Roots,
	}
	if hello.Roots == nil {
		hello.Roots = []string{}
	}
	if info := h.conn.Daemon; info.Protocol == rpc.JSON || info.Protocol == rpc.XML {
		hello.Daemon = &protocol.Daemon{Version: info.Version, LibTorrent: info.LibTorrent, RPC: string(info.Protocol)}
	}
	return h.encode("hello", hello)
}

func (h *Hub) historyFrame() ([]byte, bool) {
	samples := h.src.RateHistory("")
	points := make([]protocol.HistoryPoint, 0, len(samples))
	for _, s := range samples {
		points = append(points, protocol.HistoryPoint{TS: uint64(max(0, s.AtUnixSeconds)), Down: s.DownRate, Up: s.UpRate})
	}
	return h.encode("history", protocol.History{T: "history", Points: points})
}

// sendDetailLocked sends a detail result to the clients focused on it, or
// only to one client.
func (h *Hub) sendDetailLocked(d engine.Detail, only *client) {
	var torrent engine.Torrent
	var haveTorrent bool
	frames := map[detail.Tab][]byte{}
	frame := func(tab detail.Tab) []byte {
		if data, ok := frames[tab]; ok {
			return data
		}
		if !haveTorrent {
			torrent, haveTorrent = h.src.Torrent(d.Hash)
			if !haveTorrent {
				return nil
			}
		}
		var payload any
		switch tab {
		case detail.FilesTab:
			payload = detail.Files(d.Rows, torrent.ChunkSize)
		case detail.PeersTab:
			payload = detail.Peers(d.Rows)
		case detail.TrackersTab:
			payload = detail.Trackers(d.Rows, h.global, torrent.Flags.Has(engine.Private))
		case detail.GeneralTab:
			var meta detail.Metadata
			if h.cfg.Metadata != nil {
				meta = h.cfg.Metadata(torrent.Hash)
			}
			general := detail.General(torrent, d.Fields, d.NextAnnounce, meta)
			if h.cfg.ShareLimits != nil {
				general.ShareLimits = h.cfg.ShareLimits(torrent)
			}
			payload = general
		case detail.TransferTab:
			payload = detail.Transfer(torrent, d.Fields, h.src.RateHistory(torrent.Hash))
		case detail.PiecesTab:
			pieces, err := detail.Pieces(d.Fields, torrent.ChunkSize)
			if err != nil {
				return nil
			}
			payload = pieces
		}
		data, _ := h.encode("detail", protocol.Detail[any]{T: "detail", Hash: torrent.Hash, Tab: string(tab), Data: payload})
		frames[tab] = data
		return data
	}
	for c := range h.clients {
		if only != nil && c != only {
			continue
		}
		hash, tab := c.focusTab()
		engineTab, ok := detail.EngineTab(tab)
		if !ok || hash != d.Hash || engineTab != d.Tab {
			continue
		}
		if data := frame(tab); data != nil {
			c.enqueue(kindDetail, data)
		}
	}
}

func (h *Hub) newBrowserID() string {
	return "live-" + itoa(h.nextBrowser.Add(1))
}

func itoa(n uint64) string {
	var b [20]byte
	i := len(b)
	for {
		i--
		b[i] = byte('0' + n%10)
		n /= 10
		if n == 0 {
			return string(b[i:])
		}
	}
}
