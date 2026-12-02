package hub

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"math/rand/v2"
	"net/http"
	"net/http/httptest"
	"os"
	"slices"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/coder/websocket"
	"github.com/santhosh-tekuri/jsonschema/v6"

	"rstorrent/web/internal/engine"
	"rstorrent/web/internal/rpc"
	"rstorrent/web/internal/rpc/wire"
	"rstorrent/web/protocol"
)

// fakeSource is an engine stand-in with rows the test mutates.
type fakeSource struct {
	mu        sync.Mutex
	epoch     string
	rows      map[engine.ID]engine.Torrent
	interests map[string]engine.Interest
	history   []engine.RateSample
}

func newFakeSource(n int) *fakeSource {
	s := &fakeSource{epoch: "e1", rows: map[engine.ID]engine.Torrent{}, interests: map[string]engine.Interest{}}
	for i := range n {
		s.rows[engine.ID(i)] = fakeRow(i)
	}
	return s
}

func fakeRow(i int) engine.Torrent {
	t := engine.Torrent{ID: engine.ID(i)}
	t.Hash = fmt.Sprintf("%040X", i+1)
	t.Name = fmt.Sprintf("torrent-%05d.iso", i)
	t.Size, t.Completed = 1<<30, uint64(i)<<20
	t.Label, t.TrackerHost, t.Directory = []string{"", "iso", "archive"}[i%3], "tracker.example", "/mnt/data"
	t.AddedAt, t.ChunkSize = 1_795_000_000+int64(i), 1<<20
	t.Status = engine.Seeding
	return t
}

func (s *fakeSource) Epoch() string { s.mu.Lock(); defer s.mu.Unlock(); return s.epoch }
func (s *fakeSource) Snapshot() engine.Snapshot {
	s.mu.Lock()
	defer s.mu.Unlock()
	rows := make([]engine.Torrent, 0, len(s.rows))
	for _, r := range s.rows {
		rows = append(rows, r)
	}
	return engine.Snapshot{Epoch: s.epoch, Rows: rows, Connection: engine.ConnectionState{
		Phase: engine.Connected, Daemon: rpc.DaemonInfo{Version: "0.15.7", LibTorrent: "0.15.7", Protocol: rpc.JSON},
	}}
}
func (s *fakeSource) Rows(ids []engine.ID) []engine.Torrent {
	s.mu.Lock()
	defer s.mu.Unlock()
	var out []engine.Torrent
	for _, id := range ids {
		if r, ok := s.rows[id]; ok {
			out = append(out, r)
		}
	}
	return out
}
func (s *fakeSource) Torrent(hash string) (engine.Torrent, bool) {
	s.mu.Lock()
	defer s.mu.Unlock()
	for _, r := range s.rows {
		if r.Hash == hash {
			return r, true
		}
	}
	return engine.Torrent{}, false
}
func (s *fakeSource) RateHistory(string) []engine.RateSample { return s.history }
func (s *fakeSource) SetInterest(browser string, interest engine.Interest) {
	s.mu.Lock()
	s.interests[browser] = interest
	s.mu.Unlock()
}
func (s *fakeSource) RemoveBrowser(browser string) {
	s.mu.Lock()
	delete(s.interests, browser)
	s.mu.Unlock()
}

func (s *fakeSource) interest() (engine.Interest, int) {
	s.mu.Lock()
	defer s.mu.Unlock()
	for _, i := range s.interests {
		return i, len(s.interests)
	}
	return engine.Interest{}, 0
}

var schema = func() *jsonschema.Compiler {
	file, err := os.Open("../../protocol/schema.json")
	if err != nil {
		panic(err)
	}
	defer file.Close()
	root, err := jsonschema.UnmarshalJSON(file)
	if err != nil {
		panic(err)
	}
	compiler := jsonschema.NewCompiler()
	if err := compiler.AddResource("https://rstorrent.invalid/protocol/v0/schema.json", root); err != nil {
		panic(err)
	}
	return compiler
}()

func validate(t *testing.T, data []byte) string {
	t.Helper()
	var head struct{ T string }
	json.Unmarshal(data, &head)
	name := map[string]string{
		"hello": "Hello", "snapshot": "Snapshot", "delta": "Delta", "global": "Global", "history": "History",
		"detail": "Detail", "event": "Event", "resync": "Resync",
	}[head.T]
	if name == "" {
		t.Fatalf("unknown frame %s", data[:min(80, len(data))])
	}
	definition, err := schema.Compile("https://rstorrent.invalid/protocol/v0/schema.json#/definitions/" + name)
	if err != nil {
		t.Fatal(err)
	}
	value, err := jsonschema.UnmarshalJSON(bytes.NewReader(data))
	if err != nil {
		t.Fatal(err)
	}
	if err := definition.Validate(value); err != nil {
		t.Fatalf("invalid %s: %v\n%.400s", name, err, data)
	}
	return head.T
}

type browser struct {
	t    *testing.T
	conn *websocket.Conn
	view *table
}

func connect(t *testing.T, server *httptest.Server, user string) *browser {
	t.Helper()
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	conn, _, err := websocket.Dial(ctx, "ws"+strings.TrimPrefix(server.URL, "http")+"/?user="+user, nil)
	if err != nil {
		t.Fatal(err)
	}
	conn.SetReadLimit(64 << 20)
	t.Cleanup(func() { conn.CloseNow() })
	return &browser{t: t, conn: conn, view: newTable()}
}

// next reads one frame, validates it and applies it to the browser's view.
func (b *browser) next() (string, []byte) {
	b.t.Helper()
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	_, data, err := b.conn.Read(ctx)
	if err != nil {
		b.t.Fatalf("read: %v", err)
	}
	kind := validate(b.t, data)
	b.view.apply(b.t, kind, data)
	return kind, data
}

// until reads frames until one of kind arrives.
func (b *browser) until(kind string) []byte {
	b.t.Helper()
	for {
		if got, data := b.next(); got == kind {
			return data
		}
	}
}

func (b *browser) send(frame string) {
	b.t.Helper()
	if err := b.conn.Write(context.Background(), websocket.MessageText, []byte(frame)); err != nil {
		b.t.Fatal(err)
	}
}

// table rebuilds rows from snapshots and deltas the way a browser must.
type table struct {
	epoch string
	seq   uint64
	rows  map[uint32][]any
	dict  [kinds][]string
}

func newTable() *table { return &table{rows: map[uint32][]any{}} }

func (v *table) appendDict(t *testing.T, d protocol.Dictionary, base protocol.DictionaryBase) {
	lists := [kinds][]string{d.Labels, d.Trackers, d.Directories, d.Messages}
	bases := [kinds]uint64{base.Labels, base.Trackers, base.Directories, base.Messages}
	for k := range kinds {
		if int(bases[k]) > len(v.dict[k]) {
			t.Fatalf("dictionary gap: base %d, have %d", bases[k], len(v.dict[k]))
		}
		for i, s := range lists[k] {
			at := int(bases[k]) + i
			if at < len(v.dict[k]) {
				if v.dict[k][at] != s {
					t.Fatalf("dictionary %d entry %d changed from %q to %q", k, at, v.dict[k][at], s)
				}
				continue
			}
			v.dict[k] = append(v.dict[k], s)
		}
	}
}

func (v *table) addRows(rows struct {
	IDs  []uint32 `json:"ids"`
	Cols [][]any  `json:"cols"`
}) {
	for i, id := range rows.IDs {
		row := make([]any, len(rows.Cols))
		for c := range rows.Cols {
			row[c] = rows.Cols[c][i]
		}
		v.rows[id] = row
	}
}

func (v *table) apply(t *testing.T, kind string, data []byte) {
	switch kind {
	case "resync":
		v.rows, v.dict = map[uint32][]any{}, [kinds][]string{}
	case "snapshot":
		var s struct {
			Epoch string `json:"epoch"`
			Seq   uint64 `json:"seq"`
			IDs   []uint32
			Cols  [][]any
			Dict  protocol.Dictionary
		}
		json.Unmarshal(data, &s)
		v.epoch, v.seq, v.rows, v.dict = s.Epoch, s.Seq, map[uint32][]any{}, [kinds][]string{}
		v.appendDict(t, s.Dict, protocol.DictionaryBase{})
		v.addRows(struct {
			IDs  []uint32 `json:"ids"`
			Cols [][]any  `json:"cols"`
		}{s.IDs, s.Cols})
	case "delta":
		var d struct {
			Seq   uint64 `json:"seq"`
			Added struct {
				IDs  []uint32 `json:"ids"`
				Cols [][]any  `json:"cols"`
			}
			Removed  []uint32
			Changed  [][]any
			Dict     protocol.Dictionary
			DictBase protocol.DictionaryBase
		}
		json.Unmarshal(data, &d)
		if d.Seq != v.seq+1 {
			t.Fatalf("sequence gap: have %d, got %d", v.seq, d.Seq)
		}
		v.seq = d.Seq
		v.appendDict(t, d.Dict, d.DictBase)
		for _, id := range d.Removed {
			delete(v.rows, id)
		}
		v.addRows(d.Added)
		for _, run := range d.Changed {
			row := v.rows[uint32(run[0].(float64))]
			if row == nil {
				t.Fatalf("change for unknown row %v", run[0])
			}
			for i := 1; i+1 < len(run); i += 2 {
				row[int(run[i].(float64))] = run[i+1]
			}
		}
	}
}

// decoded returns a row with dictionary columns resolved to strings.
func (v *table) decoded(id uint32) []any {
	row := slices.Clone(v.rows[id])
	for col, kind := range map[int]int{colLabel: labels, colTracker: trackers, colDirectory: directories, colMessage: messages} {
		row[col] = v.dict[kind][int(row[col].(float64))]
	}
	return row
}

// expected encodes a source row the same way.
func expected(t engine.Torrent) []any {
	d := newDictionary()
	row := make([]any, columnCount)
	for col := range columnCount {
		row[col] = value(t, col, d)
	}
	for col, kind := range map[int]int{colLabel: labels, colTracker: trackers, colDirectory: directories, colMessage: messages} {
		row[col] = d.values[kind][row[col].(int)]
	}
	data, _ := json.Marshal(row)
	var out []any
	json.Unmarshal(data, &out)
	return out
}

func (v *table) matches(t *testing.T, src *fakeSource) {
	t.Helper()
	src.mu.Lock()
	defer src.mu.Unlock()
	if len(v.rows) != len(src.rows) {
		t.Fatalf("browser has %d rows, source %d", len(v.rows), len(src.rows))
	}
	for id, row := range src.rows {
		if _, ok := v.rows[uint32(id)]; !ok {
			t.Fatalf("browser lacks row %d", id)
		}
		got, want := v.decoded(uint32(id)), expected(row)
		gotJSON, _ := json.Marshal(got)
		wantJSON, _ := json.Marshal(want)
		if !bytes.Equal(gotJSON, wantJSON) {
			t.Fatalf("row %d:\n got %s\nwant %s", id, gotJSON, wantJSON)
		}
	}
}

func newTestHub(t *testing.T, src *fakeSource, cfg Config) (*Hub, *httptest.Server) {
	t.Helper()
	cfg.ServerVersion = "test"
	h := New(src, cfg)
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		h.Serve(w, r, protocol.User{Name: r.URL.Query().Get("user"), Role: "admin"})
	}))
	t.Cleanup(server.Close)
	return h, server
}

func TestHubSnapshotDeltaAndGlobal(t *testing.T) {
	src := newFakeSource(5)
	h, server := newTestHub(t, src, Config{Roots: []string{"/srv/downloads"}})
	b := connect(t, server, "admin")
	if kind, data := b.next(); kind != "hello" || !strings.Contains(string(data), `"rpc":"json"`) || !strings.Contains(string(data), `"roots":["/srv/downloads"]`) {
		t.Fatalf("first frame %s", data)
	}
	b.until("snapshot")
	b.view.matches(t, src)

	// A rate change goes out as one change run on the next tick.
	src.mu.Lock()
	row := src.rows[2]
	row.DownRate, row.UpRate = 1234, 56
	src.rows[2] = row
	src.mu.Unlock()
	h.Handle(engine.Update{Delta: engine.Delta{Changed: []engine.IDMask{{ID: 2, Hash: row.Hash, Mask: engine.Rates}}}})
	h.Handle(engine.Update{Global: &engine.GlobalStats{DownRate: 1234, UpRate: 56, ListenPort: 51413}})
	h.Tick(time.Unix(1_800_000_000, 0))
	delta := b.until("delta")
	if !strings.Contains(string(delta), `"changed":[[2,7,1234,8,56]]`) {
		t.Fatalf("delta %s", delta)
	}
	global := b.until("global")
	if !strings.Contains(string(global), `"down":1234`) || !strings.Contains(string(global), `"port":51413`) {
		t.Fatalf("global %s", global)
	}
	b.view.matches(t, src)

	// A quiet tick sends a global frame but no delta.
	h.Tick(time.Unix(1_800_000_001, 0))
	if kind, _ := b.next(); kind != "global" {
		t.Fatalf("quiet tick sent %s", kind)
	}
}

// TestHubModel churns rows, labels and messages for many ticks while
// browsers join at different times, and checks every browser ends up with
// exactly the source's rows.
func TestHubModel(t *testing.T) {
	src := newFakeSource(200)
	h, server := newTestHub(t, src, Config{})
	random := rand.New(rand.NewPCG(1, 2))
	var browsers []*browser
	nextID := 200
	for tick := range 60 {
		if tick%15 == 0 {
			b := connect(t, server, "admin")
			b.until("snapshot")
			browsers = append(browsers, b)
		}
		var delta engine.Delta
		src.mu.Lock()
		for range 30 {
			id := engine.ID(random.IntN(nextID))
			row, ok := src.rows[id]
			switch op := random.IntN(10); {
			case !ok:
				continue
			case op == 0:
				delete(src.rows, id)
				delta.Removed = append(delta.Removed, engine.IDMask{ID: id, Hash: row.Hash})
			case op == 1:
				row.Label = fmt.Sprintf("label-%d", random.IntN(40))
				src.rows[id] = row
				delta.Changed = append(delta.Changed, engine.IDMask{ID: id, Mask: engine.Label})
			case op == 2:
				row.Message = fmt.Sprintf("Tracker: error %d", random.IntN(20))
				row.Status = engine.Errored
				src.rows[id] = row
				delta.Changed = append(delta.Changed, engine.IDMask{ID: id, Mask: engine.Message | engine.StatusChanged})
			default:
				row.DownRate, row.Completed = uint64(random.IntN(1<<20)), row.Completed+uint64(random.IntN(1<<20))
				row.ETA = engine.OptionalUint32{Value: uint32(random.IntN(9999)), Valid: random.IntN(2) == 0}
				src.rows[id] = row
				delta.Changed = append(delta.Changed, engine.IDMask{ID: id, Mask: engine.Rates | engine.Progress | engine.ETAChanged})
			}
		}
		for range 3 {
			id := engine.ID(nextID)
			nextID++
			row := fakeRow(int(id))
			row.Directory = fmt.Sprintf("/mnt/new/%d", id)
			src.rows[id] = row
			delta.Added = append(delta.Added, engine.IDMask{ID: id, Hash: row.Hash})
		}
		src.mu.Unlock()
		h.Handle(engine.Update{Delta: delta})
		h.Tick(time.Unix(1_800_000_000+int64(tick), 0))
		for _, b := range browsers {
			b.until("global")
		}
	}
	for _, b := range browsers {
		b.view.matches(t, src)
	}
}

func TestBackpressure(t *testing.T) {
	src := newFakeSource(50)
	h := New(src, Config{QueueBytes: 4096})
	c, err := h.register(protocol.User{Name: "slow"})
	if err != nil {
		t.Fatal(err)
	}
	ctx := context.Background()
	// Drain hello and the snapshot, as a writer would.
	for range 2 {
		if _, ok := c.next(ctx); !ok {
			t.Fatal("no initial frame")
		}
	}
	// The browser stops reading while rows keep changing.
	for tick := range 40 {
		var delta engine.Delta
		src.mu.Lock()
		for id, row := range src.rows {
			row.DownRate = uint64(tick*1000 + int(id))
			src.rows[id] = row
			delta.Changed = append(delta.Changed, engine.IDMask{ID: id, Mask: engine.Rates})
		}
		src.mu.Unlock()
		h.Handle(engine.Update{Delta: delta})
		h.Tick(time.Now())
	}
	if h.Stats().DroppedDeltas == 0 {
		t.Fatal("an overfull queue must drop deltas")
	}
	c.mu.Lock()
	for _, f := range c.queue {
		if f.kind == kindDelta {
			t.Fatal("dropped deltas must leave the queue")
		}
	}
	if !c.needSnapshot || c.bytes > c.limit {
		t.Fatalf("needSnapshot=%v bytes=%d", c.needSnapshot, c.bytes)
	}
	c.mu.Unlock()

	// Once the queue drains, the browser gets a resync and a fresh snapshot.
	var kinds []string
	view := newTable()
	for {
		f, _ := c.next(ctx)
		kind := validate(t, f.data)
		view.apply(t, kind, f.data)
		kinds = append(kinds, kind)
		if kind == "snapshot" {
			break
		}
	}
	if kinds[len(kinds)-2] != "resync" {
		t.Fatalf("frames %v", kinds)
	}
	view.matches(t, src)
	h.unregister(c)
}

func TestHiddenTabsAndSubscriptions(t *testing.T) {
	src := newFakeSource(3)
	src.history = []engine.RateSample{{AtUnixSeconds: 1, DownRate: 2, UpRate: 3}, {AtUnixSeconds: 2, DownRate: 4, UpRate: 5}}
	h, server := newTestHub(t, src, Config{})
	b := connect(t, server, "admin")
	b.until("snapshot")

	b.send(`{"t":"sub","torrents":true,"global":true,"history":true}`)
	if history := b.until("history"); !strings.Contains(string(history), `{"ts":2,"down":4,"up":5}`) {
		t.Fatalf("history %s", history)
	}

	b.send(`{"t":"visibility","hidden":true}`)
	time.Sleep(50 * time.Millisecond)
	change := func(rate uint64) {
		src.mu.Lock()
		row := src.rows[1]
		row.DownRate = rate
		src.rows[1] = row
		src.mu.Unlock()
		h.Handle(engine.Update{Delta: engine.Delta{Changed: []engine.IDMask{{ID: 1, Mask: engine.Rates}}}})
		h.Tick(time.Now())
	}
	change(77)
	change(78)
	b.send(`{"t":"visibility","hidden":false}`)
	// Nothing was sent while hidden; coming back starts with a resync.
	if kind, _ := b.next(); kind != "resync" {
		t.Fatalf("after hidden: %s", kind)
	}
	b.until("snapshot")
	b.view.matches(t, src)

	b.send(`{"t":"sub","torrents":false,"global":false,"history":false}`)
	time.Sleep(50 * time.Millisecond)
	change(79)
	b.send(`{"t":"sub","torrents":true,"global":false,"history":false}`)
	if kind, _ := b.next(); kind != "resync" {
		t.Fatalf("resubscribing must resync, got %s", kind)
	}
	b.until("snapshot")
	b.view.matches(t, src)
}

func TestFocusAndDetail(t *testing.T) {
	src := newFakeSource(3)
	h, server := newTestHub(t, src, Config{})
	focused := connect(t, server, "admin")
	other := connect(t, server, "admin")
	focused.until("snapshot")
	other.until("snapshot")
	hash := fmt.Sprintf("%040x", 2) // lower case is accepted
	focused.send(`{"t":"focus","hash":"` + hash + `","tab":"files"}`)
	focused.send(`{"t":"visible","ids":[0,1]}`)
	deadline := time.Now().Add(2 * time.Second)
	for {
		interest, _ := src.interest()
		if interest.Focus.Hash == strings.ToUpper(hash) && interest.Focus.Tab == engine.FileDetails && len(interest.Visible) == 2 {
			break
		}
		if time.Now().After(deadline) {
			t.Fatalf("interest = %+v", interest)
		}
		time.Sleep(10 * time.Millisecond)
	}

	files := engine.Detail{Focus: engine.Focus{Hash: strings.ToUpper(hash), Tab: engine.FileDetails}, Rows: [][]rpc.Cell{
		{wire.Text("dir/a.iso"), wire.Integer(3 << 20), wire.Integer(3), wire.Integer(1), wire.Integer(2)},
	}}
	h.Handle(engine.Update{Detail: &files})
	data := focused.until("detail")
	if !strings.Contains(string(data), `"tab":"files"`) || !strings.Contains(string(data), `{"path":"dir/a.iso","size":3145728,"done":1048576,"priority":"high"}`) {
		t.Fatalf("detail %s", data)
	}
	// The unfocused browser gets only its global frame.
	h.Tick(time.Now())
	if kind, _ := other.next(); kind != "global" {
		t.Fatalf("unfocused browser got %s", kind)
	}

	// Refocusing shows the cached result at once.
	focused.send(`{"t":"focus","hash":null,"tab":"files"}`)
	focused.send(`{"t":"focus","hash":"` + hash + `","tab":"files"}`)
	focused.until("detail")

	// General results feed both the transfer and pieces tabs.
	focused.send(`{"t":"focus","hash":"` + hash + `","tab":"pieces"}`)
	general := engine.Detail{Focus: engine.Focus{Hash: strings.ToUpper(hash), Tab: engine.General}, Fields: []rpc.Result{
		{Value: "C0"}, {Value: "0102"}, {Value: int64(2)}, {Value: int64(1)}, {Value: int64(0)}, {Value: int64(50)}, {Value: int64(3)}, {Value: int64(0)},
	}}
	h.Handle(engine.Update{Detail: &general})
	if pieces := focused.until("detail"); !strings.Contains(string(pieces), `"data":{"count":2,"size":1048576,"have":"c0","availability":"0102"}`) {
		t.Fatalf("pieces %s", pieces)
	}

	// And the General tab, with the earliest announce and its metadata.
	focused.send(`{"t":"focus","hash":"` + hash + `","tab":"general"}`)
	general.NextAnnounce = 1796000000
	// The focus may land after the first update; poll results repeat anyway.
	var frame []byte
	for range 50 {
		h.Handle(engine.Update{Detail: &general})
		if frame = focused.until("detail"); strings.Contains(string(frame), `"tab":"general"`) {
			break
		}
	}
	if !strings.Contains(string(frame), `"tab":"general"`) || !strings.Contains(string(frame), `"nextAnnounce":1796000000`) {
		t.Fatalf("general %s", frame)
	}

	focused.send(`{"t":"focus","hash":"nope","tab":"files"}`)
	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	for {
		if _, _, err := focused.conn.Read(ctx); err != nil {
			if websocket.CloseStatus(err) != websocket.StatusPolicyViolation {
				t.Fatalf("bad focus closed with %v", err)
			}
			break
		}
	}
}

func TestLimitsEventsAndShutdown(t *testing.T) {
	src := newFakeSource(1)
	h, server := newTestHub(t, src, Config{MaxPerUser: 2})
	a := connect(t, server, "admin")
	connect(t, server, "admin").until("snapshot")
	a.until("snapshot")
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	_, response, err := websocket.Dial(ctx, "ws"+strings.TrimPrefix(server.URL, "http")+"/?user=admin", nil)
	if err == nil || response == nil || response.StatusCode != http.StatusTooManyRequests {
		t.Fatalf("third tab: %v %v", err, response)
	}
	connect(t, server, "bob").until("snapshot") // another user has their own allowance

	h.Handle(engine.Update{Event: &engine.Event{At: time.Unix(5, 0), Level: engine.Warn, Kind: engine.EventErrored, Hash: src.rows[0].Hash, Message: "Tracker: timed out"}})
	h.Handle(engine.Update{Event: &engine.Event{At: time.Unix(6, 0), Level: engine.Info, Kind: engine.EventCommandAudit, Message: "audit"}})
	h.Handle(engine.Update{Event: &engine.Event{At: time.Unix(7, 0), Level: engine.Info, Kind: engine.EventStarted, Message: "started"}})
	if event := a.until("event"); !strings.Contains(string(event), `"message":"Tracker: timed out"`) {
		t.Fatalf("event %s", event)
	}
	if event := a.until("event"); !strings.Contains(string(event), `"message":"started"`) {
		t.Fatalf("audit events must not reach browsers: %s", event)
	}

	run, stop := context.WithCancel(context.Background())
	done := make(chan struct{})
	go func() { h.Run(run); close(done) }()
	stop()
	<-done
	readCtx, cancelRead := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancelRead()
	for {
		if _, _, err := a.conn.Read(readCtx); err != nil {
			if websocket.CloseStatus(err) != websocket.StatusGoingAway {
				t.Fatalf("shutdown closed with %v", err)
			}
			break
		}
	}
}
