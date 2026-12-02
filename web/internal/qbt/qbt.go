// Package qbt translates Blackbird's torrents into qBittorrent Web API v2
// terms (plan E32.2, docs/spec/qbittorrent-api.md): states, filters and the
// JSON shapes Sonarr, Radarr and similar tools read. The api package serves
// the endpoints; this package has no I/O.
package qbt

import (
	"net/url"
	"path/filepath"
	"sort"
	"strings"

	"blackbird/web/internal/engine"
)

// The versions the API reports. Sonarr and Radarr pick their code path from
// the Web API version; 2.11 is qBittorrent 5.0, with start/stop and the
// stoppedDL/stoppedUP states.
const (
	WebAPIVersion = "2.11.2"
	AppVersion    = "v5.0.0"
)

// Infinite ETA, as qBittorrent reports it (100 days).
const InfiniteETA = 8640000

// State is a torrent's qBittorrent state.
func State(t engine.Torrent) string {
	complete := t.Size > 0 && t.Completed >= t.Size
	side := func(dl, up string) string {
		if complete {
			return up
		}
		return dl
	}
	switch t.Status {
	case engine.Errored:
		if MissingFiles(t.Message) {
			return "missingFiles"
		}
		return "error"
	case engine.Checking:
		return side("checkingDL", "checkingUP")
	case engine.FetchingMetadata:
		return "metaDL"
	case engine.QueuedStatus:
		return side("queuedDL", "queuedUP")
	case engine.Paused, engine.CompletedStatus:
		return side("stoppedDL", "stoppedUP")
	case engine.Stalled:
		return "stalledDL"
	case engine.Downloading:
		if t.Flags.Has(engine.Forced) {
			return "forcedDL"
		}
		return "downloading"
	case engine.Seeding:
		switch {
		case t.Flags.Has(engine.Forced):
			return "forcedUP"
		case t.UpRate > 0:
			return "uploading"
		}
		return "stalledUP"
	}
	return "unknown"
}

// MissingFiles matches rtorrent's messages for data gone from disk (W-S6).
func MissingFiles(message string) bool {
	return message == "Download registered as completed, but hash check returned unfinished chunks." ||
		message == "Hash check on download completion found bad chunks."
}

// Filter reports whether a torrent matches torrents/info's filter parameter.
// ok is false for a filter qBittorrent doesn't know.
func Filter(t engine.Torrent, filter string) (match, ok bool) {
	state := State(t)
	complete := t.Size > 0 && t.Completed >= t.Size
	started := t.Flags.Has(engine.Started)
	active := t.DownRate+t.UpRate > 0
	switch filter {
	case "", "all":
		return true, true
	case "downloading":
		return !complete && started, true
	case "seeding":
		return complete && started, true
	case "completed":
		return complete, true
	case "paused", "stopped":
		return !started, true
	case "resumed", "running":
		return started, true
	case "active":
		return active, true
	case "inactive":
		return !active, true
	case "stalled":
		return state == "stalledDL" || state == "stalledUP", true
	case "stalled_uploading":
		return state == "stalledUP", true
	case "stalled_downloading":
		return state == "stalledDL", true
	case "checking":
		return state == "checkingDL" || state == "checkingUP", true
	case "moving":
		return false, true
	case "errored":
		return state == "error" || state == "missingFiles", true
	}
	return false, false
}

// Paths are qBittorrent's save_path (the folder holding the torrent) and
// content_path (the file, or the multi-file torrent's own folder).
func Paths(t engine.Torrent) (save, content string) {
	if t.Flags.Has(engine.MultiFile) {
		return filepath.Dir(t.Directory), t.Directory
	}
	return t.Directory, filepath.Join(t.Directory, t.Name)
}

// Magnet builds the torrent's magnet link.
func Magnet(t engine.Torrent) string {
	var b strings.Builder
	b.WriteString("magnet:?xt=urn:btih:" + strings.ToLower(t.Hash))
	if t.Name != "" {
		b.WriteString("&dn=" + url.QueryEscape(t.Name))
	}
	for _, tracker := range Trackers(t) {
		b.WriteString("&tr=" + url.QueryEscape(tracker))
	}
	return b.String()
}

// Trackers are the torrent's tracker URLs.
func Trackers(t engine.Torrent) []string {
	var out []string
	for _, u := range strings.Split(t.TrackerURLs, "|") {
		if u != "" {
			out = append(out, u)
		}
	}
	return out
}

// Tags joins Blackbird's canonical tag list the way qBittorrent shows it.
func Tags(t engine.Torrent) string {
	if t.Tags == "" {
		return ""
	}
	return strings.ReplaceAll(t.Tags, ",", ", ")
}

// SplitList splits qBittorrent's comma or pipe lists, dropping blanks.
func SplitList(text, separator string) []string {
	var out []string
	for _, part := range strings.Split(text, separator) {
		if part = strings.TrimSpace(part); part != "" {
			out = append(out, part)
		}
	}
	return out
}

// FilePriority maps Blackbird's file priorities to qBittorrent's numbers.
func FilePriority(priority string) int {
	switch priority {
	case "skip":
		return 0
	case "high":
		return 6
	}
	return 1
}

// TrackerStatus maps a tracker to qBittorrent's 0 disabled, 1 not contacted,
// 2 working, 4 not working.
func TrackerStatus(enabled bool, success, failed int64) int {
	switch {
	case !enabled:
		return 0
	case failed > 0 && success == 0:
		return 4
	case success > 0:
		return 2
	}
	return 1
}

// Sort orders torrents by a torrents/info sort key (a JSON field name).
// Unknown keys leave the order alone.
func Sort(list []map[string]any, key string, reverse bool) {
	less := func(a, b any) bool {
		switch x := a.(type) {
		case string:
			y, _ := b.(string)
			return strings.ToLower(x) < strings.ToLower(y)
		case float64:
			y, _ := b.(float64)
			return x < y
		case int64:
			y, _ := b.(int64)
			return x < y
		case int:
			y, _ := b.(int)
			return x < y
		case bool:
			y, _ := b.(bool)
			return !x && y
		}
		return false
	}
	if len(list) == 0 {
		return
	}
	if _, known := list[0][key]; !known {
		return
	}
	sort.SliceStable(list, func(i, j int) bool {
		if reverse {
			return less(list[j][key], list[i][key])
		}
		return less(list[i][key], list[j][key])
	})
}
