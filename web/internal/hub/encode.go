package hub

import (
	"blackbird/web/internal/detail"
	"blackbird/web/internal/engine"
	"blackbird/web/protocol"
)

// Dictionary kinds, in protocol.Dictionary field order.
const (
	labels = iota
	trackers
	directories
	messages
	tagLists
	kinds
)

// dictionary interns the string columns. It only grows within an epoch, so
// an index means the same string to every client. committed marks what the
// last delta delivered; later entries go out with the next delta.
type dictionary struct {
	index     [kinds]map[string]int
	values    [kinds][]string
	committed [kinds]int
}

func newDictionary() *dictionary {
	d := &dictionary{}
	for k := range kinds {
		d.index[k] = map[string]int{}
		d.values[k] = []string{}
	}
	return d
}

func (d *dictionary) id(kind int, s string) int {
	if i, ok := d.index[kind][s]; ok {
		return i
	}
	i := len(d.values[kind])
	d.index[kind][s] = i
	d.values[kind] = append(d.values[kind], s)
	return i
}

func (d *dictionary) all() protocol.Dictionary {
	return protocol.Dictionary{
		Labels: clone(d.values[labels]), Trackers: clone(d.values[trackers]),
		Directories: clone(d.values[directories]), Messages: clone(d.values[messages]),
		Tags: clone(d.values[tagLists]),
	}
}

// commit returns the entries added since the last commit and their offsets.
func (d *dictionary) commit() (protocol.DictionaryBase, protocol.Dictionary) {
	from := d.committed
	for k := range kinds {
		d.committed[k] = len(d.values[k])
	}
	return protocol.DictionaryBase{
		Labels: uint64(from[labels]), Trackers: uint64(from[trackers]),
		Directories: uint64(from[directories]), Messages: uint64(from[messages]),
		Tags: uint64(from[tagLists]),
	}, protocol.Dictionary{
		Labels: clone(d.values[labels][from[labels]:]), Trackers: clone(d.values[trackers][from[trackers]:]),
		Directories: clone(d.values[directories][from[directories]:]), Messages: clone(d.values[messages][from[messages]:]),
		Tags: clone(d.values[tagLists][from[tagLists]:]),
	}
}

func clone(s []string) []string { return append([]string{}, s...) }

// Column indexes, matching protocol.Columns.
const (
	colHash = iota
	colName
	colSize
	colCompleted
	colStatus
	colSeeds
	colPeers
	colDown
	colUp
	colETA
	colRatio
	colLabel
	colAdded
	colTracker
	colDirectory
	colMessage
	colUploaded
	colFinished
	colQueue
	colPriority
	colFailing
	colTags
	columnCount
)

// maskColumns says which columns a change mask affects.
var maskColumns = []struct {
	mask    engine.Mask
	columns []int
}{
	{engine.Rates, []int{colDown, colUp}},
	{engine.Progress, []int{colCompleted, colRatio}},
	{engine.Uploaded, []int{colRatio, colUploaded}},
	{engine.FlagsChanged, []int{colStatus, colFailing}},
	{engine.SwarmChanged, []int{colFailing}},
	{engine.StatusChanged, []int{colStatus}},
	{engine.Peers, []int{colSeeds, colPeers}},
	{engine.ETAChanged, []int{colETA}},
	{engine.Name, []int{colName}},
	{engine.Size, []int{colSize, colRatio}},
	{engine.Label, []int{colLabel}},
	{engine.Dates, []int{colAdded, colFinished}},
	{engine.Queue, []int{colQueue}},
	{engine.Priority, []int{colPriority}},
	{engine.Tracker, []int{colTracker}},
	{engine.Directory, []int{colDirectory}},
	{engine.Message, []int{colMessage}},
	{engine.TagsChanged, []int{colTags}},
}

func columnsFor(mask engine.Mask) []int {
	var seen [columnCount]bool
	var out []int
	for _, entry := range maskColumns {
		if mask&entry.mask == 0 {
			continue
		}
		for _, c := range entry.columns {
			if !seen[c] {
				seen[c] = true
				out = append(out, c)
			}
		}
	}
	return out
}

func added(t engine.Torrent) uint64 { return uint64(max(0, t.AddedAt)) }

func finished(t engine.Torrent) uint64 { return uint64(max(0, t.FinishedAt)) }

func queue(t engine.Torrent) *uint32 {
	if !t.QueuePosition.Valid {
		return nil
	}
	position := t.QueuePosition.Value
	return &position
}

// value encodes one cell.
func value(t engine.Torrent, column int, d *dictionary) any {
	switch column {
	case colHash:
		return t.Hash
	case colName:
		return t.Name
	case colSize:
		return t.Size
	case colCompleted:
		return t.Completed
	case colStatus:
		return t.Status.String()
	case colSeeds:
		return t.Seeds
	case colPeers:
		return t.Peers
	case colDown:
		return t.DownRate
	case colUp:
		return t.UpRate
	case colETA:
		return detail.ETA(t)
	case colRatio:
		return detail.Ratio(t)
	case colLabel:
		return d.id(labels, t.Label)
	case colAdded:
		return added(t)
	case colTracker:
		return d.id(trackers, t.TrackerHost)
	case colDirectory:
		return d.id(directories, t.Directory)
	case colMessage:
		return d.id(messages, t.Message)
	case colUploaded:
		return t.UpTotal
	case colFinished:
		return finished(t)
	case colQueue:
		return queue(t)
	case colPriority:
		return t.Priority
	case colFailing:
		return t.TrackersFailing
	case colTags:
		return d.id(tagLists, t.Tags)
	}
	return nil
}

// columns holds rows column by column with concrete slice types, so a 50k
// row snapshot encodes without boxing every cell.
type columns struct {
	hash, name, status            []string
	size, completed, down, up     []uint64
	added                         []uint64
	seeds, peers                  []uint32
	eta                           []*uint32
	ratio                         []float64
	label, tracker, dir, messages []int
	uploaded, finished            []uint64
	queue                         []*uint32
	priority                      []uint8
	failing                       []bool
	tags                          []int
}

func newColumns(n int) *columns {
	return &columns{
		hash: make([]string, 0, n), name: make([]string, 0, n), status: make([]string, 0, n),
		size: make([]uint64, 0, n), completed: make([]uint64, 0, n), down: make([]uint64, 0, n),
		up: make([]uint64, 0, n), added: make([]uint64, 0, n), seeds: make([]uint32, 0, n),
		peers: make([]uint32, 0, n), eta: make([]*uint32, 0, n), ratio: make([]float64, 0, n),
		label: make([]int, 0, n), tracker: make([]int, 0, n), dir: make([]int, 0, n), messages: make([]int, 0, n),
		uploaded: make([]uint64, 0, n), finished: make([]uint64, 0, n), queue: make([]*uint32, 0, n), priority: make([]uint8, 0, n), failing: make([]bool, 0, n),
		tags: make([]int, 0, n),
	}
}

func (c *columns) add(t engine.Torrent, d *dictionary) {
	c.hash = append(c.hash, t.Hash)
	c.name = append(c.name, t.Name)
	c.size = append(c.size, t.Size)
	c.completed = append(c.completed, t.Completed)
	c.status = append(c.status, t.Status.String())
	c.seeds = append(c.seeds, t.Seeds)
	c.peers = append(c.peers, t.Peers)
	c.down = append(c.down, t.DownRate)
	c.up = append(c.up, t.UpRate)
	c.eta = append(c.eta, detail.ETA(t))
	c.ratio = append(c.ratio, detail.Ratio(t))
	c.label = append(c.label, d.id(labels, t.Label))
	c.added = append(c.added, added(t))
	c.tracker = append(c.tracker, d.id(trackers, t.TrackerHost))
	c.dir = append(c.dir, d.id(directories, t.Directory))
	c.messages = append(c.messages, d.id(messages, t.Message))
	c.uploaded = append(c.uploaded, t.UpTotal)
	c.finished = append(c.finished, finished(t))
	c.queue = append(c.queue, queue(t))
	c.priority = append(c.priority, t.Priority)
	c.failing = append(c.failing, t.TrackersFailing)
	c.tags = append(c.tags, d.id(tagLists, t.Tags))
}

// list returns the columns in protocol.Columns order.
func (c *columns) list() []any {
	return []any{
		c.hash, c.name, c.size, c.completed, c.status, c.seeds, c.peers, c.down,
		c.up, c.eta, c.ratio, c.label, c.added, c.tracker, c.dir, c.messages,
		c.uploaded, c.finished, c.queue, priorityList(c.priority), c.failing, c.tags,
	}
}

type rowsJSON struct {
	IDs  []uint32 `json:"ids"`
	Cols []any    `json:"cols"`
}

func encodeRows(rows []engine.Torrent, d *dictionary) rowsJSON {
	ids := make([]uint32, 0, len(rows))
	cols := newColumns(len(rows))
	for _, row := range rows {
		ids = append(ids, uint32(row.ID))
		cols.add(row, d)
	}
	return rowsJSON{IDs: ids, Cols: cols.list()}
}

type snapshotJSON struct {
	T     string `json:"t"`
	Epoch string `json:"epoch"`
	Seq   uint64 `json:"seq"`
	rowsJSON
	Dict protocol.Dictionary `json:"dict"`
}

type deltaJSON struct {
	T        string                  `json:"t"`
	Seq      uint64                  `json:"seq"`
	Added    rowsJSON                `json:"added"`
	Removed  []uint32                `json:"removed"`
	Changed  [][]any                 `json:"changed"`
	Dict     protocol.Dictionary     `json:"dict"`
	DictBase protocol.DictionaryBase `json:"dictBase"`
}

// priorityList keeps priorities as JSON numbers; a []uint8 would encode as base64.
func priorityList(p []uint8) []int {
	out := make([]int, len(p))
	for i, v := range p {
		out[i] = int(v)
	}
	return out
}
