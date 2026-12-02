package detail

import (
	"os"
	"slices"
	"strings"
	"testing"

	"rstorrent/web/internal/engine"
	"rstorrent/web/internal/rpc"
	"rstorrent/web/internal/rpc/jsonrpc"
	"rstorrent/web/internal/rpc/wire"
)

// fixture decodes a recorded 0.15.7 multicall (crates/rtorrent-rpc/tests/fixtures).
func fixture(t *testing.T, name string) [][]rpc.Cell {
	t.Helper()
	body, err := os.ReadFile("../../../crates/rtorrent-rpc/tests/fixtures/" + name)
	if err != nil {
		t.Fatal(err)
	}
	var rows [][]rpc.Cell
	if _, err := jsonrpc.DecodeRows(body, func(cells []wire.Cell) error {
		rows = append(rows, slices.Clone(cells))
		return nil
	}); err != nil {
		t.Fatal(err)
	}
	return rows
}

func TestFilesFromFixture(t *testing.T) {
	// The fixture has every f.* field; keep the columns FileColumns asks for.
	var rows [][]rpc.Cell
	for _, row := range fixture(t, "f_multicall_all.json") {
		rows = append(rows, []rpc.Cell{row[rpc.FilePath], row[rpc.FileSizeBytes], row[rpc.FileSizeChunks], row[rpc.FileCompletedChunks], row[rpc.FilePriority]})
	}
	files := Files(rows, 16384)
	if len(files) != 2 || files[0].Path != "part_00.bin" || files[0].Size != 14413 || files[0].Done != 14413 || files[0].Priority != "normal" {
		t.Fatalf("files %+v", files)
	}
	partial := Files([][]rpc.Cell{{wire.Text("big"), wire.Integer(100 << 20), wire.Integer(100), wire.Integer(30), wire.Integer(0)}}, 1<<20)
	if partial[0].Done != 30<<20 || partial[0].Priority != "skip" {
		t.Fatalf("partial %+v", partial)
	}
}

func TestTrackersFromFixture(t *testing.T) {
	nodes, pex := int64(1204), true
	global := engine.GlobalStats{DHTNodes: &nodes, PEX: &pex}
	trackers := Trackers(fixture(t, "t_multicall_all.json"), global, false)
	if len(trackers) != 4 {
		t.Fatalf("trackers %+v", trackers)
	}
	first := trackers[0]
	if first.URL != "http://academictorrents.invalid/announce" || !first.Enabled || first.Seeds != nil || first.NextAnnounce != nil {
		t.Fatalf("an unscraped tracker has no counts: %+v", first)
	}
	if trackers[2].URL != DHTRow || *trackers[2].Peers != 1204 || trackers[3].URL != PEXRow || !trackers[3].Enabled {
		t.Fatalf("pseudo rows %+v %+v", trackers[2], trackers[3])
	}
	if private := Trackers(fixture(t, "t_multicall_all.json"), global, true); len(private) != 2 {
		t.Fatalf("private torrents use neither DHT nor PEX: %+v", private)
	}
	scraped := make([]rpc.Cell, len(TrackerColumns))
	for i := range scraped {
		scraped[i] = wire.Integer(0)
	}
	scraped[rpc.TrackerURL] = wire.Text("udp://t.example")
	scraped[rpc.TrackerScrapeComplete], scraped[rpc.TrackerScrapeIncomplete] = wire.Integer(38), wire.Integer(112)
	scraped[rpc.TrackerActivityTimeNext], scraped[rpc.TrackerFailedCounter] = wire.Integer(1795500000), wire.Integer(2)
	got := Trackers([][]rpc.Cell{scraped}, engine.GlobalStats{}, false)[0]
	if *got.Seeds != 38 || *got.Peers != 112 || *got.NextAnnounce != 1795500000 || got.Failures != 2 || got.Enabled {
		t.Fatalf("scraped %+v", got)
	}
}

func TestPeersAndPieces(t *testing.T) {
	if peers := Peers(fixture(t, "p_multicall_all.json")); len(peers) != 0 {
		t.Fatalf("the fixture daemon had no peers: %+v", peers)
	}
	row := make([]rpc.Cell, len(PeerColumns))
	for i := range row {
		row[i] = wire.Integer(0)
	}
	row[rpc.PeerAddress], row[rpc.PeerClientVersion] = wire.Text("192.0.2.7"), wire.Text("rTorrent 0.15.4")
	row[rpc.PeerPort], row[rpc.PeerCompletedPercent], row[rpc.PeerDownRate] = wire.Integer(51413), wire.Integer(63), wire.Integer(840_000)
	row[rpc.PeerIsEncrypted], row[rpc.PeerIsIncoming], row[rpc.PeerIsUnwanted] = wire.Integer(1), wire.Integer(1), wire.Integer(1)
	peer := Peers([][]rpc.Cell{row})[0]
	if peer.ID != "" || peer.Address != "192.0.2.7" || peer.Port != 51413 || peer.Have != 0.63 || peer.Down != 840_000 || peer.Flags != "EIU" {
		t.Fatalf("peer %+v", peer)
	}

	results := []rpc.Result{{Value: "F0C0"}, {Value: "0102030400000000"}, {Value: int64(8)}}
	pieces, err := Pieces(results, 16384)
	if err != nil || pieces.Count != 8 || pieces.Size != 16384 || pieces.Have != "f0c0" || pieces.Availability != "0102030400000000" {
		t.Fatalf("pieces %+v %v", pieces, err)
	}
}

func TestMagnetAndRatio(t *testing.T) {
	magnet := Magnet("ABCDEF0123456789ABCDEF0123456789ABCDEF01", "Debian 13 & more", []string{"udp://t.example:6969/announce"})
	if magnet != "magnet:?xt=urn:btih:abcdef0123456789abcdef0123456789abcdef01&dn=Debian%2013%20%26%20more&tr=udp%3A%2F%2Ft.example%3A6969%2Fannounce" {
		t.Fatalf("magnet %s", magnet)
	}
	torrent := engine.Torrent{Completed: 3000, UpTotal: 7231}
	if Ratio(torrent) != 2.41 || Ratio(engine.Torrent{}) != 0 {
		t.Fatalf("ratio %v", Ratio(torrent))
	}
	if tab, ok := EngineTab("pieces"); !ok || tab != engine.General {
		t.Fatal("pieces come from the General poll")
	}
	if _, ok := EngineTab("log"); ok || !strings.HasPrefix(string(FilesTab), "files") {
		t.Fatal("unknown tabs are refused")
	}
}

func TestTransferUsesGeneralFieldsAndHistory(t *testing.T) {
	torrent := engine.Torrent{}
	torrent.Size, torrent.Completed, torrent.UpTotal, torrent.ChunkSize, torrent.SizeChunks = 1000, 500, 250, 16384, 4
	torrent.Seeds, torrent.Peers, torrent.AddedAt, torrent.StartedAt = 2, 5, 100, 150
	// engine.GeneralFields order: bitfield, chunks seen, size chunks, completed chunks, skip total, peers max, peers connected, started.
	fields := []rpc.Result{{Value: "F0"}, {Value: "01"}, {Value: int64(4)}, {Value: int64(2)}, {Value: int64(77)}, {Value: int64(50)}, {Value: int64(9)}, {Value: int64(200)}}
	got := Transfer(torrent, fields, []engine.RateSample{{AtUnixSeconds: 10, DownRate: 3, UpRate: 4}})
	if got.Wasted != 77 || got.PeersMax != 50 || got.PeersConnected != 9 || got.Started != 200 || got.Added != 100 ||
		got.PieceSize != 16384 || got.Pieces != 4 || got.Ratio != 0.5 || len(got.History) != 1 || got.History[0].Down != 3 {
		t.Fatalf("transfer %+v", got)
	}
	// Without a poll it falls back to the row.
	if got := Transfer(torrent, nil, nil); got.PeersConnected != 7 || got.Started != 150 || got.History == nil {
		t.Fatalf("fallback %+v", got)
	}
}

func TestGeneralCombinesRowPollAndMetadata(t *testing.T) {
	torrent := engine.Torrent{}
	torrent.Hash, torrent.Name, torrent.Label, torrent.Tags = "AB", "debian.iso", "iso", "iso,linux"
	torrent.Size, torrent.Completed, torrent.UpTotal, torrent.ChunkSize, torrent.SizeChunks = 1000, 500, 250, 16384, 4
	torrent.AddedAt, torrent.FinishedAt, torrent.CreatedAt = 100, 0, 0
	torrent.SwarmSeeds = engine.OptionalUint32{Value: 40, Valid: true}
	// engine.GeneralFields order, ending with d.down.total and d.free_diskspace.
	fields := []rpc.Result{{Value: "F0"}, {Value: "01"}, {Value: int64(4)}, {Value: int64(2)}, {Value: int64(77)}, {Value: int64(50)}, {Value: int64(9)}, {Value: int64(200)}, {Value: int64(600)}, {Value: int64(1 << 30)}}
	got := General(torrent, fields, 1234, Metadata{Found: true, Comment: "hi", CreatedBy: "mk", CreationDate: 90})
	if got.DownloadedSession != 600 || got.Wasted != 77 || got.PeersMax != 50 || got.Started != 200 || got.NextAnnounce != 1234 ||
		got.Created != 90 || got.Comment != "hi" || !got.Metadata || len(got.Tags) != 2 || got.SwarmSeeds == nil || *got.SwarmSeeds != 40 || got.SwarmPeers != nil {
		t.Fatalf("general %+v", got)
	}
	// d.creation_date wins over the file's when rtorrent knows it.
	torrent.CreatedAt = 80
	if got := General(torrent, nil, 0, Metadata{CreationDate: 90}); got.Created != 80 || got.Metadata {
		t.Fatalf("created %+v", got)
	}
}
