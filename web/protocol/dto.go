// Package protocol contains the v0 live and REST wire types.
package protocol

import "time"

const Version = 0

// Columns fixes the indices used in deltas and the order of every row batch.
var Columns = []string{
	"hash", "name", "size", "completed", "status", "seeds", "peers",
	"down", "up", "eta", "ratio", "label", "added", "tracker", "directory", "message",
	"uploaded", "finished", "queue", "priority", "failing", "tags",
}

const (
	ColumnDown = 7
	ColumnUp   = 8
	ColumnETA  = 9
)

type User struct {
	Name string `json:"name"`
	Role string `json:"role"`
}

type Daemon struct {
	Version    string `json:"version"`
	LibTorrent string `json:"libtorrent"`
	RPC        string `json:"rpc"`
}

type Hello struct {
	T             string   `json:"t"`
	Version       int      `json:"version"`
	ServerVersion string   `json:"serverVersion"`
	Epoch         string   `json:"epoch"`
	Daemon        *Daemon  `json:"daemon"` // nil until the daemon first answers
	Columns       []string `json:"columns"`
	User          User     `json:"user"`
	// Roots are the download roots the server can reach. Empty means it
	// can't see torrent data, so moving data and deleting it are off.
	Roots []string `json:"roots"`
}

type Rows struct {
	IDs  []uint32 `json:"ids"`
	Cols [][]any  `json:"cols"`
}

type Dictionary struct {
	Labels      []string `json:"labels"`
	Trackers    []string `json:"trackers"`
	Directories []string `json:"directories"`
	Messages    []string `json:"messages"`
	// Tags holds whole tag lists ("iso,linux"), one entry per distinct list.
	Tags []string `json:"tags"`
}

type Snapshot struct {
	T     string `json:"t"`
	Epoch string `json:"epoch"`
	Seq   uint64 `json:"seq"`
	Rows
	Dict Dictionary `json:"dict"`
}

// DictionaryBase gives the index of the first entry in each of a delta's
// dictionary additions. A client skips entries it already has.
type DictionaryBase struct {
	Labels      uint64 `json:"labels"`
	Trackers    uint64 `json:"trackers"`
	Directories uint64 `json:"directories"`
	Messages    uint64 `json:"messages"`
	Tags        uint64 `json:"tags"`
}

type Delta struct {
	T        string         `json:"t"`
	Seq      uint64         `json:"seq"`
	Added    Rows           `json:"added"`
	Removed  []uint32       `json:"removed"`
	Changed  [][]any        `json:"changed"`
	Dict     Dictionary     `json:"dict"`
	DictBase DictionaryBase `json:"dictBase"`
}

type HistoryPoint struct {
	TS   uint64 `json:"ts"`
	Down uint64 `json:"down"`
	Up   uint64 `json:"up"`
}

type History struct {
	T      string         `json:"t"`
	Points []HistoryPoint `json:"points"`
}

type GlobalData struct {
	Down       uint64  `json:"down"`
	Up         uint64  `json:"up"`
	DownLimit  uint64  `json:"downLimit"`
	UpLimit    uint64  `json:"upLimit"`
	AltLimits  bool    `json:"altLimits"`
	Downloaded uint64  `json:"downloaded"`
	Uploaded   uint64  `json:"uploaded"`
	DHTNodes   *uint32 `json:"dhtNodes"`
	Port       *uint16 `json:"port"`
	Uptime     *uint64 `json:"uptime"`
	Connected  bool    `json:"connected"`
	QueueLease *string `json:"queueLease"`
	// PortStatus says whether rtorrent's port is reachable (E32.3); nil before the first check.
	PortStatus *PortStatus `json:"portStatus,omitempty"`
}

// PortStatus is the port check's verdict and how it was reached.
type PortStatus struct {
	Status string `json:"status"` // open, closed, probably-closed or unknown
	How    string `json:"how"`
}

type Global struct {
	T     string       `json:"t"`
	Point HistoryPoint `json:"point"`
	Data  GlobalData   `json:"data"`
}

type Event struct {
	T       string `json:"t"`
	TS      uint64 `json:"ts"`
	Level   string `json:"level"`
	Hash    string `json:"hash,omitempty"`
	Message string `json:"message"`
}

type Resync struct {
	T     string `json:"t"`
	Epoch string `json:"epoch"`
}

type Detail[T any] struct {
	T    string `json:"t"`
	Hash string `json:"hash"`
	Tab  string `json:"tab"`
	Data T      `json:"data"`
}

type Sub struct {
	T        string `json:"t"`
	Torrents bool   `json:"torrents"`
	Global   bool   `json:"global"`
	History  bool   `json:"history"`
}

type Focus struct {
	T    string  `json:"t"`
	Hash *string `json:"hash"`
	Tab  string  `json:"tab"`
}

type Visible struct {
	T   string   `json:"t"`
	IDs []uint32 `json:"ids"`
}

type Visibility struct {
	T      string `json:"t"`
	Hidden bool   `json:"hidden"`
}

type Filter struct {
	Search  string  `json:"search,omitempty"`
	Status  string  `json:"status,omitempty"`
	Label   *string `json:"label,omitempty"`
	Tracker *string `json:"tracker,omitempty"`
	// Failing keeps torrents whose every tracker is failing.
	Failing bool `json:"failing,omitempty"`
	// Tag keeps torrents that have this tag.
	Tag *string `json:"tag,omitempty"`
}

type Selector struct {
	Filter Filter   `json:"filter"`
	Except []string `json:"except"`
}

type Targets struct {
	Hashes   []string  `json:"hashes,omitempty"`
	Selector *Selector `json:"selector,omitempty"`
}

type ActionRequest struct {
	Targets
	Action        string  `json:"action"`
	Label         *string `json:"label,omitempty"`
	Priority      *uint8  `json:"priority,omitempty"`
	QueuePosition *uint32 `json:"queuePosition,omitempty"` // 1-based
	QueueMove     *string `json:"queueMove,omitempty"`     // top, up, down or bottom
	// Tags for add_tags, remove_tags and set_tags (docs/spec/tags.md).
	Tags []string `json:"tags,omitempty"`
	// Limits for set_limits (docs/spec/share-limits.md); null or {} clears them.
	Limits *ShareLimits `json:"limits,omitempty"`
}

// ShareLimits is one level of share limits (docs/spec/share-limits.md).
// A missing field is inherited; -1 means no limit at this level.
type ShareLimits struct {
	Ratio           *float64 `json:"ratio,omitempty"`
	SeedingMinutes  *int64   `json:"seedingMinutes,omitempty"`
	InactiveMinutes *int64   `json:"inactiveMinutes,omitempty"`
	Action          *string  `json:"action,omitempty"` // stop, remove or remove_data
}

// EffectiveLimit is one limit in force and its level: torrent, label,
// global, or rtorrent (the ratio group). -1 means a level said no limit.
type EffectiveLimit struct {
	Value float64 `json:"value"`
	From  string  `json:"from"`
}

// EffectiveAction is the action in force and its level.
type EffectiveAction struct {
	Value string `json:"value"`
	From  string `json:"from"`
}

// EffectiveShareLimits resolves a torrent's levels (docs/spec/share-limits.md).
// A missing limit is set at no level.
type EffectiveShareLimits struct {
	Ratio                 *EffectiveLimit `json:"ratio,omitempty"`
	SeedingMinutes        *EffectiveLimit `json:"seedingMinutes,omitempty"`
	InactiveMinutes       *EffectiveLimit `json:"inactiveMinutes,omitempty"`
	Action                EffectiveAction `json:"action"`
	MinimumSeedingMinutes int64           `json:"minimumSeedingMinutes"`
	Label                 string          `json:"label,omitempty"`
}

// TorrentShareLimits is GET /torrents/{hash}/share-limits.
type TorrentShareLimits struct {
	Hash      string               `json:"hash"`
	Own       ShareLimits          `json:"own"`
	Effective EffectiveShareLimits `json:"effective"`
}

// TorrentLimitList is GET /share-limits/torrents: every torrent with limits of its own.
type TorrentLimitList struct {
	Torrents map[string]ShareLimits `json:"torrents"`
}

// WatchFolder is one watched folder (plan E31.4): .torrent and .magnet
// files dropped in it are added with these options.
type WatchFolder struct {
	Path                 string   `json:"path"`
	Label                string   `json:"label,omitempty"`
	Destination          string   `json:"destination,omitempty"` // empty: the default (or the incomplete folder)
	CompletedDestination string   `json:"completedDestination,omitempty"`
	Recursive            bool     `json:"recursive,omitempty"`
	MirrorPath           bool     `json:"mirrorPath,omitempty"`
	LabelFromPath        bool     `json:"labelFromPath,omitempty"`
	Tags                 []string `json:"tags,omitempty"`
	Start                bool     `json:"start"`
	// Delete removes a file once added, instead of moving it to .added.
	Delete bool `json:"delete,omitempty"`
}

// WatchFolders is GET/PUT /watch-folders.
type WatchFolders struct {
	Folders []WatchFolder `json:"folders"`
}

// WatchPreview is a dry run for one draft and example file.
type WatchPreview struct {
	Folder       WatchFolder `json:"folder"`
	RelativePath string      `json:"relativePath"`
}

// WatchRoute describes the placement and label for a dropped descriptor.
type WatchRoute struct {
	Destination          string `json:"destination,omitempty"`
	CompletedDestination string `json:"completedDestination,omitempty"`
	Label                string `json:"label,omitempty"`
}

type WatchImport struct {
	WatchRoute
	At      time.Time `json:"at"`
	Folder  string    `json:"folder"`
	File    string    `json:"file"`
	Hash    string    `json:"hash,omitempty"`
	Status  string    `json:"status"`
	Message string    `json:"message"`
}

type WatchHistory struct {
	Imports []WatchImport `json:"imports"`
}

// TransferSchedule stores the weekly Monday-first table of local hour modes.
type TransferSchedule struct {
	Enabled  bool                  `json:"enabled"`
	Timezone string                `json:"timezone"`
	Hours    []string              `json:"hours"`
	Profiles []TransferRateProfile `json:"profiles,omitempty"`
}

type TransferRateProfile struct {
	Name    string `json:"name"`
	DownKiB int64  `json:"downKiB"`
	UpKiB   int64  `json:"upKiB"`
}

type TransferScheduleStatus struct {
	Schedule TransferSchedule `json:"schedule"`
	Active   string           `json:"active"`
	NextAt   *time.Time       `json:"nextAt,omitempty"`
	NextMode string           `json:"nextMode,omitempty"`
}

// ShareLimitSettings is GET/PUT /share-limits: the server's levels. In
// GET, global.ratio mirrors rtorrent's ratio group; PUT must leave it out.
type ShareLimitSettings struct {
	Global                ShareLimits            `json:"global"`
	Labels                map[string]ShareLimits `json:"labels"`
	MinimumSeedingMinutes int64                  `json:"minimumSeedingMinutes"`
}

type MoveRequest struct {
	Targets
	Directory string `json:"directory"`
	MoveData  *bool  `json:"moveData,omitempty"` // default true; false only changes where rtorrent looks
	Recheck   *bool  `json:"recheck,omitempty"`  // hash-check after moving
}

type RemoveRequest struct {
	Targets
	WithData bool `json:"withData"`
}

type Failure struct {
	Hash  string `json:"hash"`
	Fault string `json:"fault"`
}

type BatchResult struct {
	OK     []string  `json:"ok"`
	Failed []Failure `json:"failed"`
}

type AddOptions struct {
	Directory     string `json:"directory,omitempty"`
	Label         string `json:"label,omitempty"`
	Start         *bool  `json:"start,omitempty"`
	SkipHashCheck *bool  `json:"skipHashCheck,omitempty"`
	Sequential    *bool  `json:"sequential,omitempty"` // rtorrent has none; true is refused
	TopOfQueue    *bool  `json:"topOfQueue,omitempty"`
	// MergeTrackers adds a duplicate's new trackers to the existing torrent.
	MergeTrackers *bool `json:"mergeTrackers,omitempty"`
	// Tags for the new torrents (docs/spec/tags.md).
	Tags []string `json:"tags,omitempty"`
}

type AddLinks struct {
	URIs    []string   `json:"uris"`
	Options AddOptions `json:"options"`
}

type AddFailure struct {
	Source string `json:"source"`
	Fault  string `json:"fault"`
}

type AddResult struct {
	Accepted []string     `json:"accepted"`
	Failed   []AddFailure `json:"failed"`
}

type ErrorResponse struct {
	Error string `json:"error"`
}

type Login struct {
	Username string `json:"username"`
	Password string `json:"password"`
}

type Session struct {
	User      User   `json:"user"`
	CSRFToken string `json:"csrfToken"`
}

type File struct {
	Path     string `json:"path"`
	Size     uint64 `json:"size"`
	Done     uint64 `json:"done"`
	Priority string `json:"priority"`
}

type FilePriority struct {
	Indexes  []uint32 `json:"indexes"`
	Priority string   `json:"priority"`
}

// MediaInfo is a bounded metadata report for one completed torrent file.
type MediaInfo struct {
	Name      string       `json:"name"`
	Tracks    []MediaTrack `json:"tracks"`
	Truncated bool         `json:"truncated"`
}

type MediaTrack struct {
	Title  string       `json:"title"`
	Fields []MediaField `json:"fields"`
}

type MediaField struct {
	Label string `json:"label"`
	Value string `json:"value"`
}

type DiskSpaceSettings struct {
	Enabled    bool     `json:"enabled"`
	Automatic  bool     `json:"automatic"`
	MinimumGiB uint32   `json:"minimumGiB"`
	MinimumPct uint32   `json:"minimumPercent"`
	Folders    []string `json:"folders"`
}

type DiskSpaceVolume struct {
	ID     string   `json:"id"`
	Paths  []string `json:"paths"`
	Status string   `json:"status"`
	Free   *uint64  `json:"free"`
	Total  *uint64  `json:"total"`
}

type DiskSpaceView struct {
	Settings DiskSpaceSettings `json:"settings"`
	Checked  *time.Time        `json:"checked,omitempty"`
	Volumes  []DiskSpaceVolume `json:"volumes"`
}

type Peer struct {
	// ID is rtorrent's peer id, for disconnecting or banning the peer.
	ID      string  `json:"id"`
	Address string  `json:"address"`
	Port    uint16  `json:"port"`
	Client  string  `json:"client"`
	Have    float64 `json:"have"`
	Down    uint64  `json:"down"`
	Up      uint64  `json:"up"`
	Flags   string  `json:"flags"`
}

type Tracker struct {
	URL          string  `json:"url"`
	Enabled      bool    `json:"enabled"`
	Seeds        *uint32 `json:"seeds"`
	Peers        *uint32 `json:"peers"`
	NextAnnounce *uint64 `json:"nextAnnounce"`
	Failures     uint32  `json:"failures"`
}

// PeerAction disconnects or bans peers of one torrent by id.
type PeerAction struct {
	Action string   `json:"action"`
	IDs    []string `json:"ids"`
}

type TrackerMutation struct {
	Action string  `json:"action"`
	URL    string  `json:"url,omitempty"`
	Group  *uint32 `json:"group,omitempty"`
	Index  *uint32 `json:"index,omitempty"`
}

type Transfer struct {
	Size       uint64  `json:"size"`
	Done       uint64  `json:"done"`
	Downloaded uint64  `json:"downloaded"`
	Uploaded   uint64  `json:"uploaded"`
	Down       uint64  `json:"down"`
	Up         uint64  `json:"up"`
	Ratio      float64 `json:"ratio"`
	ETA        *uint32 `json:"eta"`
	Directory  string  `json:"directory"`
	Private    bool    `json:"private"`
	// PieceSize and Pieces are the piece length in bytes and the count.
	PieceSize uint32 `json:"pieceSize"`
	Pieces    uint32 `json:"pieces"`
	// Wasted is d.skip.total: received bytes that weren't needed.
	Wasted         uint64 `json:"wasted"`
	PeersConnected uint32 `json:"peersConnected"`
	PeersMax       uint32 `json:"peersMax"`
	Seeds          uint32 `json:"seeds"`
	Peers          uint32 `json:"peers"`
	// Added and Started are Unix seconds; 0 when unknown or never started.
	Added   int64 `json:"added"`
	Started int64 `json:"started"`
	// History is the torrent's last five minutes of rates, one point per
	// second with activity; seconds without points were idle.
	History []HistoryPoint `json:"history"`
}

// General is the General tab (E30.1): everything about one torrent that
// fits on one screen. Times are Unix seconds, 0 when unknown or never.
type General struct {
	Hash              string   `json:"hash"`
	Name              string   `json:"name"`
	Label             string   `json:"label"`
	Tags              []string `json:"tags"`
	Size              uint64   `json:"size"`
	Completed         uint64   `json:"completed"`
	DownloadedSession uint64   `json:"downloadedSession"` // d.down.total
	Uploaded          uint64   `json:"uploaded"`          // d.up.total
	Ratio             float64  `json:"ratio"`
	Wasted            uint64   `json:"wasted"` // d.skip.total
	PieceSize         uint32   `json:"pieceSize"`
	Pieces            uint32   `json:"pieces"`
	PeersConnected    uint32   `json:"peersConnected"`
	PeersMax          uint32   `json:"peersMax"`
	Seeds             uint32   `json:"seeds"`
	Peers             uint32   `json:"peers"`
	SwarmSeeds        *uint32  `json:"swarmSeeds"`
	SwarmPeers        *uint32  `json:"swarmPeers"`
	NextAnnounce      int64    `json:"nextAnnounce"`
	Directory         string   `json:"directory"`
	Added             int64    `json:"added"`
	Started           int64    `json:"started"`
	Finished          int64    `json:"finished"`
	Created           int64    `json:"created"`
	// Metadata says whether the .torrent was readable; without it CreatedBy
	// and Comment are unknown rather than empty.
	Metadata  bool   `json:"metadata"`
	CreatedBy string `json:"createdBy"`
	Comment   string `json:"comment"`
	Private   bool   `json:"private"`
	// ShareLimits are the limits in force and where each comes from (E31.2).
	ShareLimits *EffectiveShareLimits `json:"shareLimits,omitempty"`
}

// WhyAnswer is one reason from the Why? rules (docs/spec/why.md).
type WhyAnswer struct {
	Code     string `json:"code"`
	Severity string `json:"severity"`
	Message  string `json:"message"`
	Action   string `json:"action,omitempty"`
}

// Why is GET /torrents/{hash}/why: the answers, most important first.
type Why struct {
	Hash    string      `json:"hash"`
	Answers []WhyAnswer `json:"answers"`
}

type Pieces struct {
	Count        uint32 `json:"count"`
	Size         uint32 `json:"size"`
	Have         string `json:"have"`
	Availability string `json:"availability"`
}

// AutomationAction is one action the automation runner would take now
// (GET /automation/preview); Blocked says why it is waiting, if it is.
type AutomationAction struct {
	Rule    string   `json:"rule"`
	Reason  string   `json:"reason"`
	Hashes  []string `json:"hashes"`
	Blocked string   `json:"blocked,omitempty"`
}

type AutomationPreview struct {
	Actions []AutomationAction `json:"actions"`
}

type Magnet struct {
	URI string `json:"uri"`
}

type Settings struct {
	Values    map[string]any   `json:"values"`
	Catalogue []SettingKey     `json:"catalogue,omitempty"`
	Polling   *PollingSettings `json:"polling,omitempty"`
}

type SettingOption struct {
	Value string `json:"value"`
	Label string `json:"label"`
}

type SettingKey struct {
	ID      string          `json:"id"`
	Label   string          `json:"label"`
	Section string          `json:"section"`
	Kind    string          `json:"kind"`
	Unit    string          `json:"unit,omitempty"`
	Hint    string          `json:"hint,omitempty"`
	Min     int64           `json:"min"`
	Max     int64           `json:"max"`
	Path    bool            `json:"path,omitempty"`
	Options []SettingOption `json:"options,omitempty"`
}

type PollingSettings struct {
	Overrides map[string]string `json:"overrides"`
	ActiveMS  int64             `json:"activeMs"`
	FullMS    int64             `json:"fullMs"`
	Backoff   uint8             `json:"backoff"`
}

type RCSnippet struct {
	Text string `json:"text"`
}

// Volume is a configured filesystem; sizes are null when the server can't see it.
type Volume struct {
	Path  string  `json:"path"`
	Name  string  `json:"name"`
	Total *uint64 `json:"total"`
	Free  *uint64 `json:"free"`
}

type LabelUsage struct {
	Label string `json:"label"`
	Bytes uint64 `json:"bytes"`
}

type Stats struct {
	Volumes    []Volume     `json:"volumes"`
	Labels     []LabelUsage `json:"labels"`
	Downloaded uint64       `json:"downloaded"` // this rtorrent session
	Uploaded   uint64       `json:"uploaded"`
	Uptime     *uint64      `json:"uptime"` // rtorrent can't report it (W-S5)
}

type SettingFailure struct {
	Key   string `json:"key"`
	Fault string `json:"fault"`
}

// SettingsResult answers PATCH /settings: every value afterwards, and the
// keys that could not be changed.
type SettingsResult struct {
	Values map[string]any   `json:"values"`
	Failed []SettingFailure `json:"failed"`
}

type CompletePath struct {
	Paths []string `json:"paths"`
}

type Preferences struct {
	Columns      *[]string `json:"columns,omitempty"`
	Accent       *string   `json:"accent,omitempty"`
	Sort         *string   `json:"sort,omitempty"`
	Descending   *bool     `json:"descending,omitempty"`
	Sidebar      *bool     `json:"sidebar,omitempty"`
	DetailHeight *uint32   `json:"detailHeight,omitempty"`
	DetailOpen   *bool     `json:"detailOpen,omitempty"`
	SidebarWidth *uint32   `json:"sidebarWidth,omitempty"`
	DetailTab    *string   `json:"detailTab,omitempty"`
	Filters      *Filter   `json:"filters,omitempty"`
	// FacetedCounts makes each sidebar group count with the other groups' filters.
	FacetedCounts *bool `json:"facetedCounts,omitempty"`
	// ConfirmRemove is false after "Don't ask again" on removing (data stays).
	ConfirmRemove *bool `json:"confirmRemove,omitempty"`
	// LabelPaths is each label's default save path.
	LabelPaths *map[string]string `json:"labelPaths,omitempty"`
	// LabelIncomplete is each label's folder for unfinished downloads (E31.3).
	LabelIncomplete *map[string]string `json:"labelIncomplete,omitempty"`
	LabelColors     *map[string]string `json:"labelColors,omitempty"`
	TagColors       *map[string]string `json:"tagColors,omitempty"`
	Notifications   *bool              `json:"notifications,omitempty"`
}

type OK struct {
	OK bool `json:"ok"`
}

type Setup struct {
	Token    string `json:"token"`
	Username string `json:"username"`
	Password string `json:"password"`
}

type PasswordChange struct {
	Current string `json:"current"`
	New     string `json:"new"`
}

type SessionInfo struct {
	Key      string `json:"key"`
	Created  uint64 `json:"created"`
	LastSeen uint64 `json:"lastSeen"`
	Address  string `json:"address"`
	Agent    string `json:"agent"`
	Current  bool   `json:"current"`
}

type SessionList struct {
	Sessions []SessionInfo `json:"sessions"`
}

// SystemLogEntry is one retained, source-labelled entry in the operator log.
type SystemLogEntry struct {
	At              time.Time `json:"at"`
	Source          string    `json:"source"`
	Level           string    `json:"level"`
	Message         string    `json:"message"`
	Summary         string    `json:"summary"`
	Hash            string    `json:"hash,omitempty"`
	JobID           string    `json:"jobId,omitempty"`
	ApproximateTime bool      `json:"approximateTime,omitempty"`
}

type SystemLog struct {
	Entries  []SystemLogEntry `json:"entries"`
	HostLog  string           `json:"hostLog"`
	Retained bool             `json:"retained"`
}

type DiagnosticCheck struct {
	ID       string `json:"id"`
	Group    string `json:"group"`
	Label    string `json:"label"`
	Status   string `json:"status"`
	Evidence string `json:"evidence"`
	Next     string `json:"next"`
}

type DiagnosticReport struct {
	At                time.Time         `json:"at"`
	Checks            []DiagnosticCheck `json:"checks"`
	Redacted          string            `json:"redacted"`
	ExternalPortCheck bool              `json:"externalPortCheck"`
}

// AccountingStatus describes collection coverage (not the daemon session).
type AccountingStatus struct {
	Since    *time.Time `json:"since,omitempty"`
	Updated  *time.Time `json:"updated,omitempty"`
	Retained bool       `json:"retained"`
	Problem  string     `json:"problem,omitempty"`
}

type TrafficRow struct {
	Period     string `json:"period"`
	Downloaded uint64 `json:"downloaded"`
	Uploaded   uint64 `json:"uploaded"`
}
type TrafficGroup struct {
	Key        string `json:"key"`
	Name       string `json:"name"`
	Downloaded uint64 `json:"downloaded"`
	Uploaded   uint64 `json:"uploaded"`
}
type TrafficReport struct {
	AccountingStatus
	Period   string         `json:"period"`
	Group    string         `json:"group"`
	Filtered bool           `json:"filtered"`
	Rows     []TrafficRow   `json:"rows"`
	Groups   []TrafficGroup `json:"groups"`
}
type TorrentActivity struct {
	At      time.Time `json:"at"`
	Kind    string    `json:"kind"`
	Hash    string    `json:"hash"`
	Name    string    `json:"name"`
	Label   string    `json:"label"`
	Tracker string    `json:"tracker"`
	Live    bool      `json:"live,omitempty"`
}
type TorrentHistory struct {
	AccountingStatus
	Entries  []TorrentActivity `json:"entries"`
	Labels   []string          `json:"labels"`
	Trackers []string          `json:"trackers"`
	Total    int               `json:"total"`
}

// RSSFeed is a subscription and an ordered list of automatic download rules.
type RSSFeed struct {
	ID              string    `json:"id,omitempty"`
	Name            string    `json:"name"`
	URL             string    `json:"url"`
	Enabled         bool      `json:"enabled"`
	IntervalMinutes int       `json:"intervalMinutes"`
	IncludeExisting bool      `json:"includeExisting"`
	Rules           []RSSRule `json:"rules"`
}
type RSSRule struct {
	Name        string   `json:"name"`
	Enabled     bool     `json:"enabled"`
	Match       string   `json:"match"`
	Include     string   `json:"include"`
	Exclude     string   `json:"exclude,omitempty"`
	Destination string   `json:"destination,omitempty"`
	Label       string   `json:"label,omitempty"`
	Tags        []string `json:"tags,omitempty"`
	Start       bool     `json:"start"`
}
type RSSSettings struct {
	Feeds []RSSFeed `json:"feeds"`
}
type RSSActivity struct {
	At      time.Time `json:"at"`
	FeedID  string    `json:"feedId"`
	Feed    string    `json:"feed"`
	Title   string    `json:"title"`
	Rule    string    `json:"rule,omitempty"`
	Hash    string    `json:"hash,omitempty"`
	Status  string    `json:"status"`
	Message string    `json:"message"`
}
type RSSStatus struct {
	FeedID      string     `json:"feedId"`
	Checked     *time.Time `json:"checked,omitempty"`
	Error       string     `json:"error,omitempty"`
	Initialized bool       `json:"initialized"`
}
type RSSView struct {
	RSSSettings
	Statuses []RSSStatus   `json:"statuses"`
	History  []RSSActivity `json:"history"`
}
type RSSPreviewItem struct {
	Title    string `json:"title"`
	Rule     string `json:"rule,omitempty"`
	Download bool   `json:"download"`
}
type RSSPreview struct {
	Items []RSSPreviewItem `json:"items"`
}
