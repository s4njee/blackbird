package engine

import (
	"net/url"
	"strconv"
	"strings"

	"rstorrent/web/internal/rpc"
)

var slimFields = []rpc.DownloadField{
	rpc.DownloadHash, rpc.DownloadState, rpc.DownloadIsOpen, rpc.DownloadIsActive,
	rpc.DownloadComplete, rpc.DownloadHashing, rpc.DownloadDownRate, rpc.DownloadUpRate,
	rpc.DownloadCompletedBytes, rpc.DownloadMessage, rpc.DownloadPeersAccounted,
	rpc.DownloadPeersComplete, rpc.DownloadUpTotal, rpc.DownloadQueued,
	rpc.DownloadPausedByRstorrent, rpc.DownloadForced,
}

var staticFields = []rpc.DownloadField{
	rpc.DownloadHash, rpc.DownloadName, rpc.DownloadSizeBytes, rpc.DownloadChunkSize,
	rpc.DownloadSizeChunks, rpc.DownloadCustom1, rpc.DownloadDirectory, rpc.DownloadLoadDate,
	rpc.DownloadCreationDate, rpc.DownloadAddTime, rpc.DownloadIsMultiFile, rpc.DownloadSizeFiles,
	rpc.DownloadIsPrivate, rpc.DownloadTimestampStarted, rpc.DownloadTimestampFinished,
	rpc.DownloadPriority, rpc.DownloadQueuePosition, rpc.DownloadThrottleName, rpc.DownloadTrackerURLs,
	rpc.DownloadTags, rpc.DownloadLimits,
}

var generalFields = []rpc.DownloadField{
	rpc.DownloadBitfield, rpc.DownloadChunksSeen, rpc.DownloadSizeChunks, rpc.DownloadCompletedChunks,
	rpc.DownloadSkipTotal, rpc.DownloadPeersMax, rpc.DownloadPeersConnected, rpc.DownloadTimestampStarted,
	rpc.DownloadDownTotal, rpc.DownloadFreeDiskspace,
}

func intAt(row []rpc.Cell, i int) int64 {
	n, _ := row[i].Int()
	return n
}

func textAt(row []rpc.Cell, i int) string {
	s, _ := row[i].String()
	return s
}

func flagIf(condition bool, flag Flags) Flags {
	if condition {
		return flag
	}
	return 0
}

func slimFromCells(row []rpc.Cell) SlimRow {
	return SlimRow{
		Hash: rowHash(textAt(row, 0)),
		Flags: flagIf(intAt(row, 1) == 1, Started) |
			flagIf(intAt(row, 2) != 0, Open) |
			flagIf(intAt(row, 3) != 0, Transferring) |
			flagIf(intAt(row, 4) != 0, Complete) |
			flagIf(intAt(row, 5) != 0, Hashing) |
			flagIf(textAt(row, 13) == "1", Queued) |
			flagIf(textAt(row, 14) == "1", PausedByUs) |
			flagIf(textAt(row, 15) == "1", Forced),
		DownRate: uint64(max(0, intAt(row, 6))), UpRate: uint64(max(0, intAt(row, 7))),
		Completed: uint64(max(0, intAt(row, 8))), Message: textAt(row, 9),
		Peers: intAt(row, 10), Seeds: intAt(row, 11), UpTotal: uint64(max(0, intAt(row, 12))),
	}
}

func staticFromCells(row []rpc.Cell) StaticRow {
	added, _ := strconv.ParseInt(strings.TrimSpace(textAt(row, 9)), 10, 64)
	if added <= 0 {
		added = intAt(row, 7)
	}
	position, err := strconv.ParseUint(strings.TrimSpace(textAt(row, 16)), 10, 32)
	urls := textAt(row, 18)
	first, _, _ := strings.Cut(urls, "|")
	var host string
	if u, err := url.Parse(first); err == nil {
		host = strings.ToLower(u.Hostname())
	}
	return StaticRow{
		Hash: rowHash(textAt(row, 0)), Name: textAt(row, 1), Size: uint64(max(0, intAt(row, 2))),
		ChunkSize: clampCount(intAt(row, 3)), SizeChunks: clampCount(intAt(row, 4)),
		Label: textAt(row, 5), Directory: textAt(row, 6), AddedAt: added, CreatedAt: intAt(row, 8),
		Flags: flagIf(intAt(row, 10) != 0, MultiFile) | flagIf(intAt(row, 12) != 0, Private),
		Files: clampCount(intAt(row, 11)), StartedAt: intAt(row, 13), FinishedAt: intAt(row, 14),
		Priority: uint8(min(3, max(0, intAt(row, 15)))), QueuePosition: OptionalUint32{Value: uint32(position), Valid: err == nil},
		Throttle: textAt(row, 17), TrackerURLs: urls, TrackerHost: host,
		Tags: canonicalTags(textAt(row, 19)), Limits: textAt(row, 20),
	}
}

func rowHash(hash string) string { return strings.ToUpper(hash) }

type SwarmRow struct {
	Hash   string
	Scrape string
}
