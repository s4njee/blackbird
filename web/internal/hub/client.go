package hub

import (
	"context"
	"encoding/json"
	"errors"
	"net/http"
	"strings"
	"sync"
	"time"

	"github.com/coder/websocket"

	"rstorrent/web/internal/detail"
	"rstorrent/web/internal/engine"
	"rstorrent/web/internal/httpx"
	"rstorrent/web/protocol"
)

type frameKind uint8

const (
	kindControl frameKind = iota // hello, snapshot, resync, history: never dropped
	kindDelta
	kindGlobal
	kindDetail
	kindEvent
)

var kindNames = [...]string{"control", "delta", "global", "detail", "event"}

type queued struct {
	kind frameKind
	data []byte
}

// client is one browser connection. Its fields are guarded by mu; the hub
// lock, when needed, is always taken first.
type client struct {
	hub     *Hub
	id      string
	user    string
	limit   int
	wake    chan struct{}
	done    chan struct{}
	closing sync.Once

	mu           sync.Mutex
	queue        []queued
	bytes        int
	needSnapshot bool
	torrents     bool
	global       bool
	hidden       bool
	focusHash    string
	focus        detail.Tab
	visible      []engine.ID
}

func (c *client) signal() {
	select {
	case c.wake <- struct{}{}:
	default:
	}
}

// enqueue queues a frame. Deltas need a consistent stream, so if the
// browser falls behind, its pending deltas are dropped and it gets a fresh
// snapshot once the queue drains. Global frames replace older ones.
func (c *client) enqueue(kind frameKind, data []byte) {
	c.mu.Lock()
	defer c.mu.Unlock()
	switch kind {
	case kindDelta:
		if c.hidden || !c.torrents || c.needSnapshot {
			return
		}
		if c.bytes+len(data) > c.limit {
			c.dropLocked(kindDelta)
			c.needSnapshot = true
			c.hub.dropped.Add(1)
			c.signal()
			return
		}
	case kindGlobal:
		if c.hidden || !c.global {
			return
		}
		c.dropLocked(kindGlobal)
	case kindDetail, kindEvent:
		if c.hidden || c.bytes+len(data) > c.limit {
			return
		}
	}
	c.queue = append(c.queue, queued{kind, data})
	c.bytes += len(data)
	c.signal()
}

func (c *client) dropLocked(kind frameKind) {
	kept := c.queue[:0]
	for _, f := range c.queue {
		if f.kind == kind {
			c.bytes -= len(f.data)
		} else {
			kept = append(kept, f)
		}
	}
	clear(c.queue[len(kept):])
	c.queue = kept
}

// resync makes the client start over from a new snapshot.
func (c *client) resync() {
	c.mu.Lock()
	c.dropLocked(kindDelta)
	c.needSnapshot = true
	c.mu.Unlock()
	c.signal()
}

func (c *client) focusTab() (string, detail.Tab) {
	c.mu.Lock()
	defer c.mu.Unlock()
	return c.focusHash, c.focus
}

func (c *client) interest() engine.Interest {
	c.mu.Lock()
	defer c.mu.Unlock()
	interest := engine.Interest{Visible: append([]engine.ID(nil), c.visible...)}
	if tab, ok := detail.EngineTab(c.focus); ok && c.focusHash != "" {
		interest.Focus = engine.Focus{Hash: c.focusHash, Tab: tab}
	}
	return interest
}

// next waits for the next frame to write. When the client needs a snapshot
// and its queue is empty, it asks the hub for one first.
func (c *client) next(ctx context.Context) (queued, bool) {
	for {
		c.mu.Lock()
		if len(c.queue) > 0 {
			f := c.queue[0]
			c.queue[0] = queued{}
			c.queue = c.queue[1:]
			c.bytes -= len(f.data)
			c.mu.Unlock()
			return f, true
		}
		wantSnapshot := c.needSnapshot && c.torrents && !c.hidden
		c.mu.Unlock()
		if wantSnapshot {
			c.hub.resnapshot(c)
			continue
		}
		select {
		case <-c.wake:
		case <-c.done:
			return queued{}, false
		case <-ctx.Done():
			return queued{}, false
		}
	}
}

func (h *Hub) resnapshot(c *client) {
	h.mu.Lock()
	defer h.mu.Unlock()
	data, ok := h.snapshotLocked()
	resync, _ := h.encode("resync", protocol.Resync{T: "resync", Epoch: h.epoch})
	c.mu.Lock()
	defer c.mu.Unlock()
	if !c.needSnapshot {
		return
	}
	c.needSnapshot = false
	if !ok {
		return
	}
	for _, f := range []queued{{kindControl, resync}, {kindControl, data}} {
		c.queue = append(c.queue, f)
		c.bytes += len(f.data)
	}
}

// ErrTooManyBrowsers is returned when the connection limits are reached.
var ErrTooManyBrowsers = errors.New("too many open console tabs")

func (h *Hub) register(user protocol.User) (*client, error) {
	h.mu.Lock()
	defer h.mu.Unlock()
	if len(h.clients) >= h.cfg.MaxBrowsers || h.perUser[user.Name] >= h.cfg.MaxPerUser {
		return nil, ErrTooManyBrowsers
	}
	c := &client{
		hub: h, id: h.newBrowserID(), user: user.Name, limit: h.cfg.QueueBytes,
		wake: make(chan struct{}, 1), done: make(chan struct{}), torrents: true, global: true,
	}
	hello, ok := h.helloLocked(user)
	if !ok {
		return nil, errors.New("could not encode hello")
	}
	snapshot, ok := h.snapshotLocked()
	if !ok {
		return nil, errors.New("could not encode the snapshot")
	}
	c.queue = []queued{{kindControl, hello}, {kindControl, snapshot}}
	c.bytes = len(hello) + len(snapshot)
	h.clients[c] = struct{}{}
	h.perUser[user.Name]++
	return c, nil
}

func (h *Hub) unregister(c *client) {
	h.mu.Lock()
	delete(h.clients, c)
	if h.perUser[c.user]--; h.perUser[c.user] <= 0 {
		delete(h.perUser, c.user)
	}
	h.mu.Unlock()
	h.src.RemoveBrowser(c.id)
}

// Serve upgrades an authenticated request to the live protocol. The caller
// has already checked the session and the Origin header.
func (h *Hub) Serve(w http.ResponseWriter, r *http.Request, user protocol.User) {
	c, err := h.register(user)
	if err != nil {
		status := http.StatusServiceUnavailable
		if errors.Is(err, ErrTooManyBrowsers) {
			status = http.StatusTooManyRequests
		}
		httpx.Error(w, status, "%v", err)
		return
	}
	defer h.unregister(c)
	conn, err := websocket.Accept(w, r, &websocket.AcceptOptions{
		// The caller compared Origin with the request's own address, which
		// also works behind proxies that rewrite Host.
		InsecureSkipVerify: true,
		CompressionMode:    websocket.CompressionNoContextTakeover,
	})
	if err != nil {
		return
	}
	defer conn.CloseNow()
	conn.SetReadLimit(16 << 10)

	ctx, cancel := context.WithCancel(r.Context())
	defer cancel()
	go func() {
		// A failed write ends the connection; the hub closing it doesn't,
		// so the close frame below still goes out.
		if !h.write(ctx, conn, c) {
			cancel()
		}
	}()
	go h.ping(ctx, conn, cancel)
	closed := make(chan struct{})
	go func() {
		defer close(closed)
		select {
		case <-c.done: // the hub is shutting down
			conn.Close(websocket.StatusGoingAway, "server shutting down")
		case <-ctx.Done():
		}
	}()
	h.read(ctx, conn, c)
	cancel()
	<-closed
	c.close()
}

func (c *client) close() { c.closing.Do(func() { close(c.done) }) }

// write sends queued frames. It returns false if a write failed and true
// when the client or its context closed.
func (h *Hub) write(ctx context.Context, conn *websocket.Conn, c *client) bool {
	for {
		f, ok := c.next(ctx)
		if !ok {
			return true
		}
		deadline, stop := context.WithTimeout(ctx, 15*time.Second)
		err := conn.Write(deadline, websocket.MessageText, f.data)
		stop()
		if err != nil {
			return false
		}
		h.count(frameType(f), len(f.data))
	}
}

func frameType(f queued) string {
	if f.kind != kindControl {
		return kindNames[f.kind]
	}
	// Control frames start with {"t":"<type>".
	if s := string(f.data[:min(len(f.data), 24)]); strings.HasPrefix(s, `{"t":"`) {
		if end := strings.IndexByte(s[6:], '"'); end > 0 {
			return s[6 : 6+end]
		}
	}
	return "control"
}

func (h *Hub) ping(ctx context.Context, conn *websocket.Conn, cancel context.CancelFunc) {
	ticker := time.NewTicker(h.cfg.Ping)
	defer ticker.Stop()
	for {
		select {
		case <-ctx.Done():
			return
		case <-ticker.C:
			deadline, stop := context.WithTimeout(ctx, 10*time.Second)
			err := conn.Ping(deadline)
			stop()
			if err != nil {
				cancel()
				return
			}
		}
	}
}

type incoming struct {
	T        string   `json:"t"`
	Torrents *bool    `json:"torrents"`
	Global   *bool    `json:"global"`
	History  *bool    `json:"history"`
	Hash     *string  `json:"hash"`
	Tab      string   `json:"tab"`
	IDs      []uint32 `json:"ids"`
	Hidden   *bool    `json:"hidden"`
}

func (h *Hub) read(ctx context.Context, conn *websocket.Conn, c *client) {
	for {
		kind, payload, err := conn.Read(ctx)
		if err != nil {
			return
		}
		var frame incoming
		if kind != websocket.MessageText || json.Unmarshal(payload, &frame) != nil {
			conn.Close(websocket.StatusUnsupportedData, "expected a JSON client frame")
			return
		}
		if err := h.apply(c, frame); err != nil {
			conn.Close(websocket.StatusPolicyViolation, err.Error())
			return
		}
	}
}

var hexHash = func(s string) bool {
	if len(s) != 40 {
		return false
	}
	for _, r := range s {
		if !(r >= '0' && r <= '9' || r >= 'A' && r <= 'F') {
			return false
		}
	}
	return true
}

func (h *Hub) apply(c *client, frame incoming) error {
	switch frame.T {
	case "sub":
		if frame.Torrents == nil || frame.Global == nil || frame.History == nil {
			return errors.New("sub needs torrents, global and history")
		}
		c.mu.Lock()
		if *frame.Torrents && !c.torrents {
			c.needSnapshot = true
		}
		if !*frame.Torrents {
			c.dropLocked(kindDelta)
		}
		c.torrents, c.global = *frame.Torrents, *frame.Global
		c.mu.Unlock()
		if *frame.History {
			if data, ok := h.historyFrame(); ok {
				c.mu.Lock()
				c.queue = append(c.queue, queued{kindControl, data})
				c.bytes += len(data)
				c.mu.Unlock()
			}
		}
		c.signal()
	case "focus":
		tab := detail.Tab(frame.Tab)
		if _, ok := detail.EngineTab(tab); !ok {
			return errors.New("unknown detail tab")
		}
		hash := ""
		if frame.Hash != nil {
			hash = strings.ToUpper(*frame.Hash)
			if !hexHash(hash) {
				return errors.New("focus hash must be 40 hex digits")
			}
		}
		c.mu.Lock()
		c.focusHash, c.focus = hash, tab
		c.mu.Unlock()
		h.src.SetInterest(c.id, c.interest())
		if hash != "" {
			// Show the last result at once; the engine refreshes it shortly.
			engineTab, _ := detail.EngineTab(tab)
			h.mu.Lock()
			if cached, ok := h.details[engine.Focus{Hash: hash, Tab: engineTab}]; ok {
				h.sendDetailLocked(cached.detail, c)
			}
			h.mu.Unlock()
		}
	case "visible":
		if len(frame.IDs) > 200 {
			return errors.New("at most 200 visible ids")
		}
		ids := make([]engine.ID, len(frame.IDs))
		for i, id := range frame.IDs {
			ids[i] = engine.ID(id)
		}
		c.mu.Lock()
		c.visible = ids
		c.mu.Unlock()
		h.src.SetInterest(c.id, c.interest())
	case "visibility":
		if frame.Hidden == nil {
			return errors.New("visibility needs hidden")
		}
		c.mu.Lock()
		if *frame.Hidden && !c.hidden {
			c.dropLocked(kindDelta)
			c.dropLocked(kindGlobal)
		} else if !*frame.Hidden && c.hidden {
			c.needSnapshot = true
		}
		c.hidden = *frame.Hidden
		c.mu.Unlock()
		c.signal()
	default:
		return errors.New("unknown client frame type")
	}
	return nil
}

// Run ticks until ctx ends.
func (h *Hub) Run(ctx context.Context) {
	ticker := time.NewTicker(h.cfg.Interval)
	defer ticker.Stop()
	for {
		select {
		case <-ctx.Done():
			h.mu.Lock()
			for c := range h.clients {
				c.close()
			}
			h.mu.Unlock()
			return
		case now := <-ticker.C:
			h.Tick(now)
		}
	}
}
