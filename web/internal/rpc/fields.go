package rpc

// FieldKind is the scalar type returned on the wire. Flags use integers.
type FieldKind string

const (
	FieldInt    FieldKind = "integer"
	FieldString FieldKind = "string"
)

// Unit describes the daemon's raw value before any UI conversion.
type Unit string

const (
	UnitText          Unit = "text"
	UnitHash          Unit = "hash"
	UnitBytes         Unit = "bytes"
	UnitRate          Unit = "bytes/s"
	UnitPermille      Unit = "per-mille"
	UnitEnum          Unit = "enum"
	UnitFlag          Unit = "flag"
	UnitCount         Unit = "count"
	UnitTimestamp     Unit = "Unix seconds"
	UnitSeconds       Unit = "seconds"
	UnitPath          Unit = "path"
	UnitHexBits       Unit = "hex bitfield"
	UnitHexBytes      Unit = "hex bytes"
	UnitTimestampList Unit = "pipe-delimited Unix seconds"
	UnitURLList       Unit = "pipe-delimited URLs"
	UnitScrapeList    Unit = "pipe-delimited scrape tuples"
	UnitTagList       Unit = "comma-separated tags"
	UnitJSON          Unit = "JSON object"
	UnitURL           Unit = "URL"
	UnitID            Unit = "identifier"
	UnitAddress       Unit = "IP address"
	UnitPort          Unit = "TCP port"
	UnitPercent       Unit = "percent"
)

// Field is the canonical method, scalar kind and unit for one multicall column.
type Field struct {
	Method string
	Kind   FieldKind
	Unit   Unit
}

func fieldAt(fields []Field, index uint8) Field {
	if int(index) >= len(fields) {
		return Field{}
	}
	return fields[index]
}

func fieldIDs[F ~uint8](length int) []F {
	ids := make([]F, length)
	for i := range ids {
		ids[i] = F(i)
	}
	return ids
}

// DownloadField selects a column supported by the download multicall.
type DownloadField uint8

const (
	DownloadHash DownloadField = iota
	DownloadName
	DownloadSizeBytes
	DownloadCompletedBytes
	DownloadLeftBytes
	DownloadDownRate
	DownloadUpRate
	DownloadDownTotal
	DownloadUpTotal
	DownloadRatio
	DownloadState
	DownloadIsOpen
	DownloadIsActive
	DownloadComplete
	DownloadIsHashChecking
	DownloadHashing
	DownloadMessage
	DownloadPeersComplete
	DownloadPeersAccounted
	DownloadPeersConnected
	DownloadPeersNotConnected
	DownloadCustom1
	DownloadLoadDate
	DownloadCreationDate
	DownloadDirectory
	DownloadDirectoryBase
	DownloadBasePath
	DownloadChunkSize
	DownloadSizeChunks
	DownloadCompletedChunks
	DownloadBitfield
	DownloadChunksSeen
	DownloadPriority
	DownloadThrottleName
	DownloadTimestampStarted
	DownloadTimestampFinished
	DownloadTrackerSize
	DownloadSizeFiles
	DownloadIsMultiFile
	DownloadIsPrivate
	DownloadFreeDiskspace
	DownloadSkipTotal
	DownloadPeersMax
	DownloadTrackerNextAnnounce
	DownloadAddTime
	DownloadQueuePosition
	DownloadQueued
	DownloadPausedByRstorrent
	DownloadForced
	DownloadTrackerURLs
	DownloadTrackerScrape
	DownloadTags
	DownloadLimits
)

var downloadFields = [...]Field{
	DownloadHash:                {Method: "d.hash", Kind: FieldString, Unit: UnitHash},
	DownloadName:                {Method: "d.name", Kind: FieldString, Unit: UnitText},
	DownloadSizeBytes:           {Method: "d.size_bytes", Kind: FieldInt, Unit: UnitBytes},
	DownloadCompletedBytes:      {Method: "d.completed_bytes", Kind: FieldInt, Unit: UnitBytes},
	DownloadLeftBytes:           {Method: "d.left_bytes", Kind: FieldInt, Unit: UnitBytes},
	DownloadDownRate:            {Method: "d.down.rate", Kind: FieldInt, Unit: UnitRate},
	DownloadUpRate:              {Method: "d.up.rate", Kind: FieldInt, Unit: UnitRate},
	DownloadDownTotal:           {Method: "d.down.total", Kind: FieldInt, Unit: UnitBytes},
	DownloadUpTotal:             {Method: "d.up.total", Kind: FieldInt, Unit: UnitBytes},
	DownloadRatio:               {Method: "d.ratio", Kind: FieldInt, Unit: UnitPermille},
	DownloadState:               {Method: "d.state", Kind: FieldInt, Unit: UnitEnum},
	DownloadIsOpen:              {Method: "d.is_open", Kind: FieldInt, Unit: UnitFlag},
	DownloadIsActive:            {Method: "d.is_active", Kind: FieldInt, Unit: UnitFlag},
	DownloadComplete:            {Method: "d.complete", Kind: FieldInt, Unit: UnitFlag},
	DownloadIsHashChecking:      {Method: "d.is_hash_checking", Kind: FieldInt, Unit: UnitFlag},
	DownloadHashing:             {Method: "d.hashing", Kind: FieldInt, Unit: UnitEnum},
	DownloadMessage:             {Method: "d.message", Kind: FieldString, Unit: UnitText},
	DownloadPeersComplete:       {Method: "d.peers_complete", Kind: FieldInt, Unit: UnitCount},
	DownloadPeersAccounted:      {Method: "d.peers_accounted", Kind: FieldInt, Unit: UnitCount},
	DownloadPeersConnected:      {Method: "d.peers_connected", Kind: FieldInt, Unit: UnitCount},
	DownloadPeersNotConnected:   {Method: "d.peers_not_connected", Kind: FieldInt, Unit: UnitCount},
	DownloadCustom1:             {Method: "d.custom1", Kind: FieldString, Unit: UnitText},
	DownloadLoadDate:            {Method: "d.load_date", Kind: FieldInt, Unit: UnitTimestamp},
	DownloadCreationDate:        {Method: "d.creation_date", Kind: FieldInt, Unit: UnitTimestamp},
	DownloadDirectory:           {Method: "d.directory", Kind: FieldString, Unit: UnitPath},
	DownloadDirectoryBase:       {Method: "d.directory_base", Kind: FieldString, Unit: UnitPath},
	DownloadBasePath:            {Method: "d.base_path", Kind: FieldString, Unit: UnitPath},
	DownloadChunkSize:           {Method: "d.chunk_size", Kind: FieldInt, Unit: UnitBytes},
	DownloadSizeChunks:          {Method: "d.size_chunks", Kind: FieldInt, Unit: UnitCount},
	DownloadCompletedChunks:     {Method: "d.completed_chunks", Kind: FieldInt, Unit: UnitCount},
	DownloadBitfield:            {Method: "d.bitfield", Kind: FieldString, Unit: UnitHexBits},
	DownloadChunksSeen:          {Method: "d.chunks_seen", Kind: FieldString, Unit: UnitHexBytes},
	DownloadPriority:            {Method: "d.priority", Kind: FieldInt, Unit: UnitEnum},
	DownloadThrottleName:        {Method: "d.throttle_name", Kind: FieldString, Unit: UnitText},
	DownloadTimestampStarted:    {Method: "d.timestamp.started", Kind: FieldInt, Unit: UnitTimestamp},
	DownloadTimestampFinished:   {Method: "d.timestamp.finished", Kind: FieldInt, Unit: UnitTimestamp},
	DownloadTrackerSize:         {Method: "d.tracker_size", Kind: FieldInt, Unit: UnitCount},
	DownloadSizeFiles:           {Method: "d.size_files", Kind: FieldInt, Unit: UnitCount},
	DownloadIsMultiFile:         {Method: "d.is_multi_file", Kind: FieldInt, Unit: UnitFlag},
	DownloadIsPrivate:           {Method: "d.is_private", Kind: FieldInt, Unit: UnitFlag},
	DownloadFreeDiskspace:       {Method: "d.free_diskspace", Kind: FieldInt, Unit: UnitBytes},
	DownloadSkipTotal:           {Method: "d.skip.total", Kind: FieldInt, Unit: UnitBytes},
	DownloadPeersMax:            {Method: "d.peers_max", Kind: FieldInt, Unit: UnitCount},
	DownloadTrackerNextAnnounce: {Method: "cat=\"$t.multicall=,t.activity_time_next=,cat=|\"", Kind: FieldString, Unit: UnitTimestampList},
	DownloadAddTime:             {Method: "d.custom=addtime", Kind: FieldString, Unit: UnitTimestamp},
	DownloadQueuePosition:       {Method: "d.custom=rstorrent.qpos", Kind: FieldString, Unit: UnitCount},
	DownloadQueued:              {Method: "d.custom=rstorrent.queued", Kind: FieldString, Unit: UnitFlag},
	DownloadPausedByRstorrent:   {Method: "d.custom=rstorrent.paused", Kind: FieldString, Unit: UnitFlag},
	DownloadForced:              {Method: "d.custom=rstorrent.forced", Kind: FieldString, Unit: UnitFlag},
	DownloadTrackerURLs:         {Method: "cat=\"$t.multicall=,t.url=,cat=|\"", Kind: FieldString, Unit: UnitURLList},
	DownloadTrackerScrape:       {Method: "cat=\"$t.multicall=,t.is_enabled=,cat=:,t.scrape_complete=,cat=:,t.scrape_incomplete=,cat=:,t.failed_counter=,cat=|\"", Kind: FieldString, Unit: UnitScrapeList},
	DownloadTags:                {Method: "d.custom=rstorrent.tags", Kind: FieldString, Unit: UnitTagList},
	DownloadLimits:              {Method: "d.custom=rstorrent.limits", Kind: FieldString, Unit: UnitJSON},
}

func (f DownloadField) Field() Field { return fieldAt(downloadFields[:], uint8(f)) }

// DownloadFields returns all supported columns in recording order.
func DownloadFields() []DownloadField { return fieldIDs[DownloadField](len(downloadFields)) }

// TrackerField selects a column supported by the tracker multicall.
type TrackerField uint8

const (
	TrackerURL TrackerField = iota
	TrackerGroup
	TrackerIsEnabled
	TrackerIsBusy
	TrackerScrapeComplete
	TrackerScrapeIncomplete
	TrackerScrapeDownloaded
	TrackerActivityTimeNext
	TrackerActivityTimeLast
	TrackerFailedCounter
	TrackerSuccessCounter
	TrackerLatestEvent
	TrackerNormalInterval
	TrackerType
)

var trackerFields = [...]Field{
	TrackerURL:              {Method: "t.url", Kind: FieldString, Unit: UnitURL},
	TrackerGroup:            {Method: "t.group", Kind: FieldInt, Unit: UnitEnum},
	TrackerIsEnabled:        {Method: "t.is_enabled", Kind: FieldInt, Unit: UnitFlag},
	TrackerIsBusy:           {Method: "t.is_busy", Kind: FieldInt, Unit: UnitFlag},
	TrackerScrapeComplete:   {Method: "t.scrape_complete", Kind: FieldInt, Unit: UnitCount},
	TrackerScrapeIncomplete: {Method: "t.scrape_incomplete", Kind: FieldInt, Unit: UnitCount},
	TrackerScrapeDownloaded: {Method: "t.scrape_downloaded", Kind: FieldInt, Unit: UnitCount},
	TrackerActivityTimeNext: {Method: "t.activity_time_next", Kind: FieldInt, Unit: UnitTimestamp},
	TrackerActivityTimeLast: {Method: "t.activity_time_last", Kind: FieldInt, Unit: UnitTimestamp},
	TrackerFailedCounter:    {Method: "t.failed_counter", Kind: FieldInt, Unit: UnitCount},
	TrackerSuccessCounter:   {Method: "t.success_counter", Kind: FieldInt, Unit: UnitCount},
	TrackerLatestEvent:      {Method: "t.latest_event", Kind: FieldInt, Unit: UnitEnum},
	TrackerNormalInterval:   {Method: "t.normal_interval", Kind: FieldInt, Unit: UnitSeconds},
	TrackerType:             {Method: "t.type", Kind: FieldInt, Unit: UnitEnum},
}

func (f TrackerField) Field() Field { return fieldAt(trackerFields[:], uint8(f)) }

// TrackerFields returns all supported columns in recording order.
func TrackerFields() []TrackerField { return fieldIDs[TrackerField](len(trackerFields)) }

// FileField selects a column supported by the file multicall.
type FileField uint8

const (
	FilePath FileField = iota
	FileFrozenPath
	FileSizeBytes
	FileSizeChunks
	FileCompletedChunks
	FilePriority
)

var fileFields = [...]Field{
	FilePath:            {Method: "f.path", Kind: FieldString, Unit: UnitPath},
	FileFrozenPath:      {Method: "f.frozen_path", Kind: FieldString, Unit: UnitPath},
	FileSizeBytes:       {Method: "f.size_bytes", Kind: FieldInt, Unit: UnitBytes},
	FileSizeChunks:      {Method: "f.size_chunks", Kind: FieldInt, Unit: UnitCount},
	FileCompletedChunks: {Method: "f.completed_chunks", Kind: FieldInt, Unit: UnitCount},
	FilePriority:        {Method: "f.priority", Kind: FieldInt, Unit: UnitEnum},
}

func (f FileField) Field() Field { return fieldAt(fileFields[:], uint8(f)) }

// FileFields returns all supported columns in recording order.
func FileFields() []FileField { return fieldIDs[FileField](len(fileFields)) }

// PeerField selects a column supported by the peer multicall.
type PeerField uint8

const (
	PeerID PeerField = iota
	PeerAddress
	PeerPort
	PeerClientVersion
	PeerCompletedPercent
	PeerDownRate
	PeerUpRate
	PeerDownTotal
	PeerUpTotal
	PeerIsEncrypted
	PeerIsIncoming
	PeerIsSnubbed
	PeerIsObfuscated
	PeerIsPreferred
	PeerIsUnwanted
	PeerPeerRate
)

var peerFields = [...]Field{
	PeerID:               {Method: "p.id", Kind: FieldString, Unit: UnitID},
	PeerAddress:          {Method: "p.address", Kind: FieldString, Unit: UnitAddress},
	PeerPort:             {Method: "p.port", Kind: FieldInt, Unit: UnitPort},
	PeerClientVersion:    {Method: "p.client_version", Kind: FieldString, Unit: UnitText},
	PeerCompletedPercent: {Method: "p.completed_percent", Kind: FieldInt, Unit: UnitPercent},
	PeerDownRate:         {Method: "p.down_rate", Kind: FieldInt, Unit: UnitRate},
	PeerUpRate:           {Method: "p.up_rate", Kind: FieldInt, Unit: UnitRate},
	PeerDownTotal:        {Method: "p.down_total", Kind: FieldInt, Unit: UnitBytes},
	PeerUpTotal:          {Method: "p.up_total", Kind: FieldInt, Unit: UnitBytes},
	PeerIsEncrypted:      {Method: "p.is_encrypted", Kind: FieldInt, Unit: UnitFlag},
	PeerIsIncoming:       {Method: "p.is_incoming", Kind: FieldInt, Unit: UnitFlag},
	PeerIsSnubbed:        {Method: "p.is_snubbed", Kind: FieldInt, Unit: UnitFlag},
	PeerIsObfuscated:     {Method: "p.is_obfuscated", Kind: FieldInt, Unit: UnitFlag},
	PeerIsPreferred:      {Method: "p.is_preferred", Kind: FieldInt, Unit: UnitFlag},
	PeerIsUnwanted:       {Method: "p.is_unwanted", Kind: FieldInt, Unit: UnitFlag},
	PeerPeerRate:         {Method: "p.peer_rate", Kind: FieldInt, Unit: UnitRate},
}

func (f PeerField) Field() Field { return fieldAt(peerFields[:], uint8(f)) }

// PeerFields returns all supported columns in recording order.
func PeerFields() []PeerField { return fieldIDs[PeerField](len(peerFields)) }
