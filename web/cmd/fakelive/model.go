package main

import (
	"fmt"
	"strconv"
	"time"

	"blackbird/web/protocol"
)

var names = []string{
	"debian-13.1.0-amd64-DVD-L.iso", "ubuntu-26.04-desktop-amd64.iso",
	"archlinux-2026.11.01-x86_64.iso", "linux-6.14.9.tar.xz",
	"Fedora-Workstation-Live.iso", "NASA-Apollo-17-scans.zip",
	"OpenStreetMap-planet.pbf", "LibreOffice-packages.tar.zst",
}

var dictionary = protocol.Dictionary{
	Labels:      []string{"", "iso", "archive", "kernel", "apps", "media"},
	Trackers:    []string{"", "torrent.ubuntu.com", "bittorrent.debian.org", "linuxtracker.org", "academictorrents.com"},
	Directories: []string{"/mnt/data", "/mnt/archive", "/mnt/scratch"},
	Messages:    []string{"", "Tracker: timed out"},
	Tags:        []string{"", "linux", "iso,linux", "seedbox"},
}

var mockUser = protocol.User{Name: "demo", Role: "admin"}

type model struct {
	start    time.Time
	epoch    string
	count    int
	churn    uint64
	active   []int
	activeAt []int
}

func newModel(count, churn int, now time.Time) *model {
	m := &model{start: now, epoch: strconv.FormatInt(now.UnixNano(), 36), count: count, activeAt: make([]int, count)}
	for id := range count {
		m.activeAt[id] = -1
		if state := status(id); state == "Downloading" || state == "Seeding" {
			m.activeAt[id] = len(m.active)
			m.active = append(m.active, id)
		}
	}
	m.churn = uint64(min(churn, len(m.active)))
	return m
}

func status(id int) string {
	switch id % 100 {
	case 0, 1:
		return "Checking"
	case 2, 3, 4:
		return "Errored"
	case 5:
		return "Fetching metadata"
	case 6, 7:
		return "Stalled"
	}
	switch pct := id % 100; {
	case pct < 22:
		return "Downloading"
	case pct < 76:
		return "Seeding"
	case pct < 88:
		return "Paused"
	case pct < 95:
		return "Completed"
	default:
		return "Queued"
	}
}

func hash(id int) string {
	return fmt.Sprintf("%040X", id+1)
}

func name(id int) string {
	return fmt.Sprintf("%s [%05d]", names[id%len(names)], id+1)
}

func (m *model) lookup(raw string) (int, bool) {
	encoded, err := strconv.ParseUint(raw, 16, 32)
	if err != nil || encoded == 0 || encoded > uint64(m.count) {
		return 0, false
	}
	id := int(encoded - 1)
	return id, raw == hash(id)
}

func (m *model) sequence(now time.Time) uint64 {
	return uint64(max(0, now.Sub(m.start)/time.Second))
}

func (m *model) lastChange(id int, seq uint64) uint64 {
	if m.activeAt[id] < 0 || m.churn == 0 {
		return 0
	}
	slot := uint64(m.activeAt[id])
	limit := seq * m.churn
	if limit <= slot {
		return 0
	}
	n := uint64(len(m.active))
	event := limit - 1 - (limit-1-slot)%n
	return event/m.churn + 1
}

func progress(id int) (uint64, uint64) {
	size := uint64(100+id%4096) * 1024 * 1024
	switch status(id) {
	case "Fetching metadata":
		return 0, 0
	case "Seeding", "Completed":
		return size, size
	default:
		return size, size * uint64(id%100) / 100
	}
}

func rates(id int, seq uint64) (uint64, uint64, *uint32) {
	seed := uint64(id+1)*1103515245 + seq*123457
	switch status(id) {
	case "Downloading":
		down := 32000 + seed%4500000
		up := 8000 + seed%190000
		size, done := progress(id)
		eta := uint32((size - done) / down)
		return down, up, &eta
	case "Seeding":
		return 0, 16000 + seed%500000, nil
	default:
		return 0, 0, nil
	}
}

func emptyRows(capacity int) protocol.Rows {
	row := protocol.Rows{IDs: make([]uint32, 0, capacity), Cols: make([][]any, len(protocol.Columns))}
	for col := range row.Cols {
		row.Cols[col] = make([]any, 0, capacity)
	}
	return row
}

func (m *model) snapshot(seq uint64) protocol.Snapshot {
	rows := emptyRows(m.count)
	for id := range m.count {
		size, done := progress(id)
		down, up, eta := rates(id, m.lastChange(id, seq))
		var seeds any = id % 97
		if status(id) == "Seeding" {
			seeds = nil
		}
		msg := 0
		if status(id) == "Errored" {
			msg = 1
		}
		row := [...]any{
			hash(id), name(id), size, done, status(id), seeds, id % 119, down, up, eta,
			float64(id%700) / 100, id % len(dictionary.Labels), m.start.Unix() - int64(id)*600,
			id % len(dictionary.Trackers), id % len(dictionary.Directories), msg,
			done * uint64(id%700) / 100, finishedAt(id, m.start), queuePosition(id), id % 4, status(id) == "Errored", id % len(dictionary.Tags),
		}
		rows.IDs = append(rows.IDs, uint32(id))
		for col, value := range row {
			rows.Cols[col] = append(rows.Cols[col], value)
		}
	}
	return protocol.Snapshot{T: "snapshot", Epoch: m.epoch, Seq: seq, Rows: rows, Dict: dictionary}
}

func (m *model) delta(seq uint64) protocol.Delta {
	changed := make([][]any, 0, m.churn)
	for offset := range m.churn {
		slot := ((seq-1)*m.churn + offset) % uint64(len(m.active))
		id := m.active[slot]
		down, up, eta := rates(id, seq)
		changed = append(changed, []any{uint32(id), protocol.ColumnDown, down, protocol.ColumnUp, up, protocol.ColumnETA, eta})
	}
	return protocol.Delta{
		T: "delta", Seq: seq, Added: emptyRows(0), Removed: []uint32{}, Changed: changed,
		Dict: protocol.Dictionary{Labels: []string{}, Trackers: []string{}, Directories: []string{}, Messages: []string{}, Tags: []string{}},
	}
}

func (m *model) global(seq uint64, ts uint64) protocol.Global {
	point := protocol.HistoryPoint{TS: ts}
	if len(m.active) != 0 {
		point.Down = uint64(len(m.active)) * (590000 + seq*7193%200000)
		point.Up = uint64(len(m.active)) * (190000 + seq*4817%80000)
	}
	nodes, port, uptime := uint32(1204), uint16(51413), seq
	return protocol.Global{T: "global", Point: point, Data: protocol.GlobalData{
		Down: point.Down, Up: point.Up, DHTNodes: &nodes, Port: &port, Uptime: &uptime, Connected: true,
		Downloaded: 7600000000000 + seq*590000, Uploaded: 18400000000000 + seq*190000,
	}}
}

func (m *model) history(now time.Time, seq uint64) protocol.History {
	points := make([]protocol.HistoryPoint, 3600)
	for i := range points {
		age := uint64(len(points) - 1 - i)
		points[i] = m.global(seq+3600-age, uint64(now.Unix())-age).Point
	}
	points[len(points)-1] = m.global(seq, uint64(now.Unix())).Point
	return protocol.History{T: "history", Points: points}
}

func (m *model) detail(id int, tab string, seq uint64) any {
	size, done := progress(id)
	down, up, eta := rates(id, m.lastChange(id, seq))
	switch tab {
	case "files":
		return []protocol.File{{Path: name(id), Size: size, Done: done, Priority: "normal"}}
	case "peers":
		return []protocol.Peer{{ID: "1", Address: "192.0.2.12", Port: 51413, Client: "rTorrent", Have: 0.63, Down: down, Up: up, Flags: "E"}}
	case "trackers":
		seeds, peers := uint32(38), uint32(112)
		return []protocol.Tracker{{URL: "https://tracker.invalid/announce", Enabled: true, Seeds: &seeds, Peers: &peers}}
	case "general":
		seeds := uint32(38)
		return protocol.General{Hash: hash(id), Name: name(id), Label: dictionary.Labels[id%len(dictionary.Labels)], Tags: []string{},
			Size: size, Completed: done, DownloadedSession: done, Uploaded: done / 2, Ratio: 0.5, PieceSize: 1 << 20, Pieces: 8,
			PeersConnected: 1, PeersMax: 50, SwarmSeeds: &seeds, Directory: dictionary.Directories[id%len(dictionary.Directories)],
			Added: m.start.Unix() - int64(id)*600, Started: m.start.Unix(), Metadata: true, CreatedBy: "mktorrent 1.1", Comment: "Synthetic torrent"}
	case "transfer":
		return protocol.Transfer{Size: size, Done: done, Downloaded: done, Uploaded: done / 2,
			Down: down, Up: up, ETA: eta, Ratio: 0.5, Directory: dictionary.Directories[id%len(dictionary.Directories)],
			PieceSize: 1 << 20, Pieces: 8, PeersConnected: 1, PeersMax: 50, History: []protocol.HistoryPoint{}}
	case "pieces":
		return protocol.Pieces{Count: 8, Size: 1 << 20, Have: "cd", Availability: "0102020003010102"}
	default:
		return nil
	}
}

func finishedAt(id int, start time.Time) int64 {
	if size, done := progress(id); size > 0 && done == size {
		return start.Unix() - int64(id)*300
	}
	return 0
}

func queuePosition(id int) any {
	if status(id) == "Queued" {
		return id%50 + 1
	}
	return nil
}
