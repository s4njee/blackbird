// Package detail converts rtorrent's per-torrent rows into the console's
// Files, Peers, Trackers, Transfer and Pieces types. The live hub and the
// REST endpoints share it, so both deliver identical data.
package detail

import (
	"fmt"
	"math"
	"net/url"
	"strings"

	"rstorrent/web/internal/engine"
	"rstorrent/web/internal/rpc"
	"rstorrent/web/protocol"
)

// Tab is a console detail tab name.
type Tab string

const (
	GeneralTab  Tab = "general"
	FilesTab    Tab = "files"
	PeersTab    Tab = "peers"
	TrackersTab Tab = "trackers"
	TransferTab Tab = "transfer"
	PiecesTab   Tab = "pieces"
	// WhyTab is answered over REST only (E30.3); focusing it polls nothing.
	WhyTab Tab = "why"
)

// Known reports whether the console has a tab by this name.
func Known(tab Tab) bool {
	_, polled := EngineTab(tab)
	return polled || tab == WhyTab
}

// EngineTab maps a console tab to the engine's polling tab. Transfer and
// Pieces both come from the General poll.
func EngineTab(tab Tab) (engine.DetailTab, bool) {
	switch tab {
	case FilesTab:
		return engine.FileDetails, true
	case PeersTab:
		return engine.PeerDetails, true
	case TrackersTab:
		return engine.TrackerDetails, true
	case GeneralTab, TransferTab, PiecesTab:
		return engine.General, true
	}
	return 0, false
}

// FileColumns, PeerColumns and TrackerColumns are the multicall columns the
// converters expect, matching the engine's detail polls.
var (
	FileColumns    = []rpc.FileField{rpc.FilePath, rpc.FileSizeBytes, rpc.FileSizeChunks, rpc.FileCompletedChunks, rpc.FilePriority}
	PeerColumns    = rpc.PeerFields()
	TrackerColumns = rpc.TrackerFields()
)

func integer(row []rpc.Cell, i int) int64 {
	if i >= len(row) {
		return 0
	}
	n, _ := row[i].Int()
	return n
}

func text(row []rpc.Cell, i int) string {
	if i >= len(row) {
		return ""
	}
	s, _ := row[i].String()
	return s
}

func unsigned(n int64) uint64 { return uint64(max(0, n)) }

var priorityNames = map[int64]string{0: "skip", 1: "normal", 2: "high"}

// PriorityValue is the inverse of the file priority names.
func PriorityValue(name string) (int64, bool) {
	for value, n := range priorityNames {
		if n == name {
			return value, true
		}
	}
	return 0, false
}

// Files converts rows in FileColumns order. Done bytes are estimated from
// completed chunks, since rtorrent reports no per-file byte count.
func Files(rows [][]rpc.Cell, chunkSize uint32) []protocol.File {
	files := make([]protocol.File, 0, len(rows))
	for _, row := range rows {
		size := unsigned(integer(row, 1))
		done := min(size, unsigned(integer(row, 3))*uint64(chunkSize))
		if integer(row, 2) > 0 && integer(row, 3) >= integer(row, 2) {
			done = size
		}
		priority, ok := priorityNames[integer(row, 4)]
		if !ok {
			priority = "normal"
		}
		files = append(files, protocol.File{Path: text(row, 0), Size: size, Done: done, Priority: priority})
	}
	return files
}

// peer flag letters, as in the desktop's Peers tab and rtorrent's own UI.
var peerFlags = []struct {
	field  rpc.PeerField
	letter byte
}{
	{rpc.PeerIsEncrypted, 'E'}, {rpc.PeerIsObfuscated, 'O'}, {rpc.PeerIsIncoming, 'I'},
	{rpc.PeerIsSnubbed, 'S'}, {rpc.PeerIsPreferred, 'P'}, {rpc.PeerIsUnwanted, 'U'},
}

// Peers converts rows in PeerColumns order.
func Peers(rows [][]rpc.Cell) []protocol.Peer {
	peers := make([]protocol.Peer, 0, len(rows))
	for _, row := range rows {
		var flags strings.Builder
		for _, flag := range peerFlags {
			if integer(row, int(flag.field)) != 0 {
				flags.WriteByte(flag.letter)
			}
		}
		have := math.Min(1, math.Max(0, float64(integer(row, int(rpc.PeerCompletedPercent)))/100))
		peers = append(peers, protocol.Peer{
			ID:      text(row, int(rpc.PeerID)),
			Address: text(row, int(rpc.PeerAddress)),
			Port:    uint16(min(65535, unsigned(integer(row, int(rpc.PeerPort))))),
			Client:  text(row, int(rpc.PeerClientVersion)),
			Have:    have,
			Down:    unsigned(integer(row, int(rpc.PeerDownRate))),
			Up:      unsigned(integer(row, int(rpc.PeerUpRate))),
			Flags:   flags.String(),
		})
	}
	return peers
}

// Pseudo-tracker URLs for the DHT and peer-exchange rows. They come after
// the real trackers, so tracker indexes stay those of t.multicall.
const (
	DHTRow = "[DHT]"
	PEXRow = "[Peer exchange]"
)

func optional32(n int64, valid bool) *uint32 {
	if !valid {
		return nil
	}
	v := uint32(min(math.MaxUint32, unsigned(n)))
	return &v
}

// Trackers converts rows in TrackerColumns order and appends DHT and PEX
// pseudo-rows when the daemon reports them. Private torrents use neither.
func Trackers(rows [][]rpc.Cell, global engine.GlobalStats, private bool) []protocol.Tracker {
	trackers := make([]protocol.Tracker, 0, len(rows)+2)
	for _, row := range rows {
		complete := integer(row, int(rpc.TrackerScrapeComplete))
		incomplete := integer(row, int(rpc.TrackerScrapeIncomplete))
		scraped := complete > 0 || incomplete > 0 || integer(row, int(rpc.TrackerScrapeDownloaded)) > 0 ||
			integer(row, int(rpc.TrackerSuccessCounter)) > 0
		var next *uint64
		if at := integer(row, int(rpc.TrackerActivityTimeNext)); at > 0 {
			value := uint64(at)
			next = &value
		}
		trackers = append(trackers, protocol.Tracker{
			URL:          text(row, int(rpc.TrackerURL)),
			Enabled:      integer(row, int(rpc.TrackerIsEnabled)) != 0,
			Seeds:        optional32(complete, scraped),
			Peers:        optional32(incomplete, scraped),
			NextAnnounce: next,
			Failures:     uint32(min(math.MaxUint32, unsigned(integer(row, int(rpc.TrackerFailedCounter))))),
		})
	}
	if private {
		return trackers
	}
	if global.DHTNodes != nil {
		trackers = append(trackers, protocol.Tracker{URL: DHTRow, Enabled: true, Peers: optional32(*global.DHTNodes, true)})
	}
	if global.PEX != nil {
		trackers = append(trackers, protocol.Tracker{URL: PEXRow, Enabled: *global.PEX})
	}
	return trackers
}

// Ratio is uploaded bytes over completed bytes, as rtorrent's d.ratio.
func Ratio(t engine.Torrent) float64 {
	if t.Completed == 0 {
		return 0
	}
	return math.Round(float64(t.UpTotal)/float64(t.Completed)*1000) / 1000
}

// ETA returns the smoothed estimate in seconds, or nil.
func ETA(t engine.Torrent) *uint32 {
	if !t.ETA.Valid {
		return nil
	}
	v := t.ETA.Value
	return &v
}

// general reads one field from the General poll's results
// (engine.GeneralFields order), or nil.
func general(fields []rpc.Result, field rpc.DownloadField) any {
	for i, f := range engine.GeneralFields() {
		if f == field && i < len(fields) && fields[i].Fault == nil {
			return fields[i].Value
		}
	}
	return nil
}

func generalInt(fields []rpc.Result, field rpc.DownloadField) int64 {
	n, _ := general(fields, field).(int64)
	return n
}

func clamp32(n int64) uint32 { return uint32(min(math.MaxUint32, unsigned(n))) }

// Transfer summarises one torrent from its row, the General poll's fields
// (nil when not polled) and its rate history. rtorrent's per-torrent
// download total is not polled, so downloaded is the completed byte count.
func Transfer(t engine.Torrent, fields []rpc.Result, history []engine.RateSample) protocol.Transfer {
	points := make([]protocol.HistoryPoint, 0, len(history))
	for _, s := range history {
		points = append(points, protocol.HistoryPoint{TS: uint64(max(0, s.AtUnixSeconds)), Down: s.DownRate, Up: s.UpRate})
	}
	connected := uint32(t.Peers) + uint32(t.Seeds)
	if fields != nil {
		connected = clamp32(generalInt(fields, rpc.DownloadPeersConnected))
	}
	started := t.StartedAt
	if n := generalInt(fields, rpc.DownloadTimestampStarted); n > 0 {
		started = n
	}
	return protocol.Transfer{
		Size: t.Size, Done: t.Completed, Downloaded: t.Completed, Uploaded: t.UpTotal,
		Down: t.DownRate, Up: t.UpRate, Ratio: Ratio(t), ETA: ETA(t),
		Directory: t.Directory, Private: t.Flags.Has(engine.Private),
		PieceSize: t.ChunkSize, Pieces: t.SizeChunks,
		Wasted:         unsigned(generalInt(fields, rpc.DownloadSkipTotal)),
		PeersConnected: connected, PeersMax: clamp32(generalInt(fields, rpc.DownloadPeersMax)),
		Seeds: t.Seeds, Peers: t.Peers, Added: t.AddedAt, Started: max(0, started),
		History: points,
	}
}

// Metadata is what the session copy of the .torrent adds (internal/meta).
type Metadata struct {
	Found        bool
	Comment      string
	CreatedBy    string
	CreationDate int64
}

func optional(v engine.OptionalUint32) *uint32 {
	if !v.Valid {
		return nil
	}
	value := v.Value
	return &value
}

// General builds the General tab from the row, the General poll's fields
// (nil when not polled), the earliest tracker announce and the .torrent's
// metadata.
func General(t engine.Torrent, fields []rpc.Result, nextAnnounce int64, meta Metadata) protocol.General {
	transfer := Transfer(t, fields, nil)
	created := t.CreatedAt
	if created <= 0 {
		created = meta.CreationDate
	}
	return protocol.General{
		Hash: t.Hash, Name: t.Name, Label: t.Label, Tags: append([]string{}, engine.ParseTags(t.Tags)...),
		Size: t.Size, Completed: t.Completed, DownloadedSession: unsigned(generalInt(fields, rpc.DownloadDownTotal)),
		Uploaded: t.UpTotal, Ratio: transfer.Ratio, Wasted: transfer.Wasted,
		PieceSize: t.ChunkSize, Pieces: t.SizeChunks,
		PeersConnected: transfer.PeersConnected, PeersMax: transfer.PeersMax,
		Seeds: t.Seeds, Peers: t.Peers, SwarmSeeds: optional(t.SwarmSeeds), SwarmPeers: optional(t.SwarmPeers),
		NextAnnounce: max(0, nextAnnounce), Directory: t.Directory,
		Added: max(0, t.AddedAt), Started: transfer.Started, Finished: max(0, t.FinishedAt), Created: max(0, created),
		Metadata: meta.Found, CreatedBy: meta.CreatedBy, Comment: meta.Comment,
		Private: t.Flags.Has(engine.Private),
	}
}

// Pieces converts the General poll's results (engine.GeneralFields order):
// an MSB-first bitfield and one hex byte of availability per piece.
func Pieces(fields []rpc.Result, pieceSize uint32) (protocol.Pieces, error) {
	count := generalInt(fields, rpc.DownloadSizeChunks)
	have, _ := general(fields, rpc.DownloadBitfield).(string)
	seen, _ := general(fields, rpc.DownloadChunksSeen).(string)
	have, seen = strings.ToLower(have), strings.ToLower(seen)
	if count < 0 || count > math.MaxUint32 {
		return protocol.Pieces{}, fmt.Errorf("piece count %d out of range", count)
	}
	return protocol.Pieces{Count: uint32(count), Size: pieceSize, Have: have, Availability: seen}, nil
}

// Magnet builds a magnet link from a torrent's hash, name and trackers.
func Magnet(hash, name string, trackers []string) string {
	var b strings.Builder
	b.WriteString("magnet:?xt=urn:btih:")
	b.WriteString(strings.ToLower(hash))
	if name != "" {
		b.WriteString("&dn=")
		b.WriteString(escape(name))
	}
	for _, tracker := range trackers {
		b.WriteString("&tr=")
		b.WriteString(escape(tracker))
	}
	return b.String()
}

func escape(s string) string {
	return strings.ReplaceAll(url.QueryEscape(s), "+", "%20")
}
