package protocol

import (
	"bytes"
	"encoding/json"
	"os"
	"strings"
	"testing"

	"github.com/santhosh-tekuri/jsonschema/v6"
)

const schemaURL = "https://blackbird.invalid/protocol/v0/schema.json"

func TestDTOsMatchSchema(t *testing.T) {
	source, err := os.Open("schema.json")
	if err != nil {
		t.Fatal(err)
	}
	defer source.Close()
	root, err := jsonschema.UnmarshalJSON(source)
	if err != nil {
		t.Fatal(err)
	}
	compiler := jsonschema.NewCompiler()
	if err := compiler.AddResource(schemaURL, root); err != nil {
		t.Fatal(err)
	}

	hash := "0000000000000000000000000000000000000001"
	user := User{Name: "demo", Role: "admin"}
	emptyRows := Rows{IDs: []uint32{}, Cols: [][]any{{}, {}}}
	emptyDict := Dictionary{Labels: []string{}, Trackers: []string{}, Directories: []string{}, Messages: []string{}, Tags: []string{}}
	hashes := Targets{Hashes: []string{hash}}
	selector := Targets{Selector: &Selector{Filter: Filter{Status: "stopped"}, Except: []string{hash}}}
	label, high, zero, one, top := "iso", uint8(3), uint32(0), uint32(1), "top"
	total, free, width, tab := uint64(100), uint64(80), uint32(196), "peers"
	point := HistoryPoint{TS: 1795500000, Down: 512, Up: 16}
	files := []File{{Path: "file.iso", Size: 4096, Done: 512, Priority: "normal"}}
	peers := []Peer{{ID: "a1b2", Address: "192.0.2.12", Port: 51413, Have: 0.5, Client: "rTorrent"}}
	trackers := []Tracker{{URL: "https://tracker.invalid/announce", Enabled: true}}
	seven := uint32(7)
	ratio, none, sixty, removeData := 2.5, int64(-1), int64(60), "remove_data"
	general := General{Hash: hash, Name: "debian.iso", Tags: []string{"iso", "linux"}, Size: 4096, Completed: 512, PieceSize: 16384, Pieces: 1,
		SwarmSeeds: &seven, Added: 1795000000, Metadata: true, CreatedBy: "mktorrent", Comment: "Official image"}
	effective := EffectiveShareLimits{Ratio: &EffectiveLimit{Value: 2, From: "rtorrent"}, SeedingMinutes: &EffectiveLimit{Value: -1, From: "label"},
		Action: EffectiveAction{Value: "stop", From: "global"}, MinimumSeedingMinutes: 60, Label: "tv"}
	withLimits := general
	withLimits.ShareLimits = &effective
	transfer := Transfer{Size: 4096, Done: 512, ETA: &zero, PieceSize: 16384, Pieces: 1, History: []HistoryPoint{{TS: 1, Down: 2, Up: 3}}}
	pieces := Pieces{Count: 2, Size: 16384, Have: "80", Availability: "0100"}
	cases := []struct {
		schema string
		value  any
	}{
		{"Hello", Hello{T: "hello", Version: Version, Daemon: &Daemon{RPC: "json"}, Epoch: "e", Columns: Columns, User: user, Roots: []string{"/srv/downloads"}}},
		{"Hello", Hello{T: "hello", Version: Version, Epoch: "e", Columns: Columns, User: user, Roots: []string{"/srv/downloads"}}},
		{"Snapshot", Snapshot{T: "snapshot", Epoch: "e", Rows: Rows{IDs: []uint32{1}, Cols: [][]any{{hash}, {1024}}}, Dict: emptyDict}},
		{"Delta", Delta{T: "delta", Seq: 1, Added: emptyRows, Removed: []uint32{}, Changed: [][]any{{1, 1, 1024}}, Dict: emptyDict}},
		{"Global", Global{T: "global", Point: point, Data: GlobalData{Connected: true}}},
		{"Global", Global{T: "global", Point: point, Data: GlobalData{Connected: true, PortStatus: &PortStatus{Status: "probably-closed", How: "No peer has connected."}}}},
		{"History", History{T: "history", Points: []HistoryPoint{point}}},
		{"Event", Event{T: "event", TS: point.TS, Level: "info", Message: "connected"}},
		{"Event", Event{T: "event", TS: point.TS, Level: "warn", Hash: hash, Message: "tracker timeout"}},
		{"Resync", Resync{T: "resync", Epoch: "e"}},
		{"Detail", Detail[[]File]{T: "detail", Hash: hash, Tab: "files", Data: files}},
		{"Detail", Detail[[]Peer]{T: "detail", Hash: hash, Tab: "peers", Data: peers}},
		{"Detail", Detail[[]Tracker]{T: "detail", Hash: hash, Tab: "trackers", Data: trackers}},
		{"Detail", Detail[Transfer]{T: "detail", Hash: hash, Tab: "transfer", Data: transfer}},
		{"Detail", Detail[General]{T: "detail", Hash: hash, Tab: "general", Data: general}},
		{"General", general},
		{"General", withLimits},
		{"TorrentShareLimits", TorrentShareLimits{Hash: hash, Own: ShareLimits{Ratio: &ratio}, Effective: effective}},
		{"WatchFolders", WatchFolders{Folders: []WatchFolder{{Path: "/srv/downloads/watch", Label: "tv", Tags: []string{"auto"}, Start: true}, {Path: "/srv/downloads/films", Delete: true}}}},
		{"WatchFolders", WatchFolders{Folders: []WatchFolder{}}},
		{"TorrentLimitList", TorrentLimitList{Torrents: map[string]ShareLimits{hash: {SeedingMinutes: &sixty}}}},
		{"Detail", Detail[Pieces]{T: "detail", Hash: hash, Tab: "pieces", Data: pieces}},
		{"Sub", Sub{T: "sub", Torrents: true, Global: true, History: true}},
		{"Focus", Focus{T: "focus", Hash: &hash, Tab: "peers"}},
		{"Focus", Focus{T: "focus", Tab: "files"}},
		{"Focus", Focus{T: "focus", Hash: &hash, Tab: "why"}},
		{"Why", Why{Hash: hash, Answers: []WhyAnswer{{Code: "stopped", Severity: "blocking", Message: "Stopped. Start it to download.", Action: "start"}, {Code: "no_peers", Severity: "warning", Message: "No peers are connected."}}}},
		{"Visible", Visible{T: "visible", IDs: []uint32{1, 2}}},
		{"Visibility", Visibility{T: "visibility", Hidden: true}},
		{"Login", Login{Username: "demo", Password: "example"}},
		{"Session", Session{User: user, CSRFToken: "token"}},
		{"OK", OK{OK: true}},
		{"AddOptions", AddOptions{Label: "iso"}},
		{"AddLinks", AddLinks{URIs: []string{"https://example.invalid/file.torrent"}}},
		{"AddResult", AddResult{Accepted: []string{}, Failed: []AddFailure{{Source: "bad", Fault: "invalid"}}}},
		{"Targets", selector},
		{"Targets", hashes},
		{"ActionRequest", ActionRequest{Targets: hashes, Action: "set_label", Label: &label}},
		{"ActionRequest", ActionRequest{Targets: selector, Action: "set_priority", Priority: &high}},
		{"ActionRequest", ActionRequest{Targets: hashes, Action: "queue_move", QueuePosition: &one}},
		{"ActionRequest", ActionRequest{Targets: selector, Action: "queue_move", QueueMove: &top}},
		{"ActionRequest", ActionRequest{Targets: hashes, Action: "set_limits", Limits: &ShareLimits{Ratio: &ratio, SeedingMinutes: &none, Action: &removeData}}},
		{"ActionRequest", ActionRequest{Targets: hashes, Action: "set_limits"}},
		{"ShareLimitSettings", ShareLimitSettings{Global: ShareLimits{InactiveMinutes: &sixty}, Labels: map[string]ShareLimits{"tv": {Ratio: &ratio}}, MinimumSeedingMinutes: 4320}},
		{"RemoveRequest", RemoveRequest{Targets: hashes, WithData: true}},
		{"MoveRequest", MoveRequest{Targets: selector, Directory: "/mnt/data"}},
		{"BatchResult", BatchResult{OK: []string{}, Failed: []Failure{{Hash: hash, Fault: "missing"}}}},
		{"Files", files},
		{"Peers", peers},
		{"Trackers", trackers},
		{"FilePriority", FilePriority{Indexes: []uint32{0}, Priority: "high"}},
		{"Transfer", transfer},
		{"Pieces", pieces},
		{"Magnet", Magnet{URI: "magnet:?xt=urn:btih:" + hash}},
		{"AutomationPreview", AutomationPreview{Actions: []AutomationAction{{Rule: "share-limits", Reason: "Ratio 2.00 reached", Hashes: []string{hash}}, {Rule: "watch", Reason: "Add debian.torrent", Hashes: []string{}, Blocked: "the queue is managed by desktop"}}}},
		{"AutomationPreview", AutomationPreview{Actions: []AutomationAction{}}},
		{"TrackerMutation", TrackerMutation{Action: "enable", Index: &zero}},
		{"PeerAction", PeerAction{Action: "ban", IDs: []string{"a1b2"}}},
		{"TrackerMutation", TrackerMutation{Action: "add", URL: "https://tracker.invalid/announce", Group: &zero}},
		{"Settings", Settings{Values: map[string]any{"protocol.pex": true, "throttle.global_down.rate": 0}}},
		{"RCSnippet", RCSnippet{Text: "protocol.pex.set = yes\n"}},
		{"Stats", Stats{Volumes: []Volume{{Path: "/mnt/data", Name: "data", Total: &total, Free: &free}, {Path: "/gone", Name: "gone"}}, Labels: []LabelUsage{{Label: "iso", Bytes: 20}}, Uploaded: 5}},
		{"SettingsResult", SettingsResult{Values: map[string]any{"protocol.pex": true}, Failed: []SettingFailure{{Key: "dht.mode", Fault: "refused"}}}},
		{"Preferences", Preferences{Filters: &Filter{Status: "seeding"}, DetailTab: &tab, SidebarWidth: &width}},
		{"CompletePath", CompletePath{Paths: []string{"/mnt/data"}}},
		{"Preferences", Preferences{Sort: &label}},
		{"ErrorResponse", ErrorResponse{Error: "invalid request"}},
		{"Setup", Setup{Token: "t", Username: "admin", Password: "correct horse"}},
		{"PasswordChange", PasswordChange{Current: "a", New: "b"}},
		{"SessionList", SessionList{Sessions: []SessionInfo{{Key: strings.Repeat("ab", 32), Created: 1, LastSeen: 2, Current: true}}}},
	}
	for _, tc := range cases {
		t.Run(tc.schema, func(t *testing.T) {
			definition, err := compiler.Compile(schemaURL + "#/definitions/" + tc.schema)
			if err != nil {
				t.Fatal(err)
			}
			b, err := json.Marshal(tc.value)
			if err != nil {
				t.Fatal(err)
			}
			value, err := jsonschema.UnmarshalJSON(bytes.NewReader(b))
			if err != nil {
				t.Fatal(err)
			}
			if err := definition.Validate(value); err != nil {
				t.Fatalf("invalid %s: %v\n%s", tc.schema, err, b)
			}
		})
	}
}
