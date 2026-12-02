// Package diagnose answers "why isn't this downloading?" for one torrent
// (plan E30.2). The rules, their order and their wording are specified in
// docs/spec/why.md; docs/spec/why-cases.json holds the golden cases.
package diagnose

import (
	"cmp"
	"fmt"
	"slices"
	"strconv"
	"strings"
)

// Severity orders answers: blocking first, then warnings, notes, all-clear.
type Severity string

const (
	Blocking Severity = "blocking"
	Warning  Severity = "warning"
	Note     Severity = "info"
	OK       Severity = "ok"
)

var severityRank = map[Severity]int{Blocking: 0, Warning: 1, Note: 2, OK: 3}

// Action is the fix the console offers for an answer.
type Action string

const (
	NoAction   Action = ""
	Start      Action = "start"
	ForceStart Action = "force_start"
	Recheck    Action = "recheck"
	Trackers   Action = "trackers"
	Bandwidth  Action = "bandwidth"
	Files      Action = "files"
	MoveData   Action = "move"
)

// Answer is one reason, most important first in the list Diagnose returns.
type Answer struct {
	Code     string   `json:"code"`
	Severity Severity `json:"severity"`
	Message  string   `json:"message"`
	Action   Action   `json:"action,omitempty"`
}

// Input is everything the rules look at. Pointer fields are optional: nil
// means unknown, and the rules that need them stay silent.
type Input struct {
	// From the torrent's row.
	Status             string  `json:"status"` // canonical status (docs/spec/status.md)
	Started            bool    `json:"started"`
	Open               bool    `json:"open"`
	PausedByUs         bool    `json:"pausedByUs"`
	ExternalPause      bool    `json:"externalPause"`
	Queued             bool    `json:"queued"`
	QueuePosition      *uint32 `json:"queuePosition"`
	Message            string  `json:"message"`
	Size               uint64  `json:"size"`
	Completed          uint64  `json:"completed"`
	CheckedPercent     *uint32 `json:"checkedPercent"`
	DownRate           uint64  `json:"downRate"`
	UpRate             uint64  `json:"upRate"`
	ETA                *uint32 `json:"eta"`
	Seeds              uint32  `json:"seeds"`
	Peers              uint32  `json:"peers"`
	SwarmSeeds         *uint32 `json:"swarmSeeds"`
	SwarmPeers         *uint32 `json:"swarmPeers"`
	AllTrackersFailing bool    `json:"allTrackersFailing"`

	// From the daemon and the server.
	QueueEnabled   bool    `json:"queueEnabled"`
	MaxDownloads   uint32  `json:"maxDownloads"`
	GlobalDownRate uint64  `json:"globalDownRate"`
	DownLimit      uint64  `json:"downLimit"` // bytes/s, 0 = none
	AltLimitsOn    bool    `json:"altLimitsOn"`
	ScheduleActive bool    `json:"scheduleActive"`
	FreeDisk       *uint64 `json:"freeDisk"`
	LowDisk        uint64  `json:"lowDisk"` // bytes; below it a closed torrent is probably out of space

	// From the torrent's files (nil until read).
	Files        *uint32 `json:"files"`
	SkippedFiles *uint32 `json:"skippedFiles"`

	// From the share-limit rules (E31.1), when one has acted.
	ShareLimit string `json:"shareLimit"`
}

// The two messages rtorrent sets when data it expected is missing (W-S6).
var missingData = []string{
	"Download registered as completed, but hash check returned unfinished chunks.",
	"Hash check on download completion found bad chunks.",
}

const lowDiskMessage = "Low diskspace."

func (in Input) complete() bool { return in.Size > 0 && in.Completed >= in.Size }

// Diagnose returns every answer that applies, most important first. It
// always returns at least one answer.
func Diagnose(in Input) []Answer {
	message := strings.TrimSpace(in.Message)
	var out []Answer
	add := func(code string, severity Severity, action Action, format string, args ...any) {
		out = append(out, Answer{Code: code, Severity: severity, Action: action, Message: fmt.Sprintf(format, args...)})
	}

	// Checking hides everything else: the other numbers aren't meaningful yet.
	if in.Status == "Checking" {
		if in.CheckedPercent != nil {
			add("checking", Note, NoAction, "rtorrent is checking the data on disk (%d%% done).", *in.CheckedPercent)
		} else {
			add("checking", Note, NoAction, "rtorrent is checking the data on disk.")
		}
		return out
	}

	switch {
	case slices.Contains(missingData, message):
		add("files_missing", Blocking, Recheck, "Files are missing or damaged: pieces rtorrent had are no longer on disk. Restore the files, then recheck.")
	case message == lowDiskMessage:
		add("disk_full", Blocking, MoveData, "rtorrent closed it because the disk is nearly full. Free some space or move the data, then start it.")
	case in.Started && !in.Open && message == "" && in.FreeDisk != nil && *in.FreeDisk < in.LowDisk:
		add("disk_full", Blocking, MoveData, "Probably out of disk space: only %s is free. Free some space or move the data, then start it.", bytes(*in.FreeDisk))
	case message != "" && !trackerTrouble(message):
		add("error", Blocking, Start, "rtorrent reports an error: %s", message)
	case in.ShareLimit != "":
		add("share_limit", Note, NoAction, "Stopped because it reached its share limit: %s.", in.ShareLimit)
	case in.Queued || in.Status == "Queued":
		position := ""
		if in.QueuePosition != nil {
			position = fmt.Sprintf(" at position %d", *in.QueuePosition)
		}
		limit := ""
		if in.QueueEnabled && in.MaxDownloads > 0 {
			limit = fmt.Sprintf("; %d may download at once", in.MaxDownloads)
		}
		add("queued", Blocking, ForceStart, "Waiting in the queue%s%s. Force start skips the queue.", position, limit)
	case in.ExternalPause:
		add("stopped_unexpectedly", Blocking, Start, "rtorrent stopped it without saying why, which usually means a storage problem such as a full disk or missing permissions. Check rtorrent's log, then start it.")
	case !in.Started && in.complete():
		add("stopped", Note, Start, "Finished and stopped, so it isn't seeding. Start it to seed.")
	case !in.Started:
		add("stopped", Blocking, Start, "Stopped. Start it to download.")
	case in.PausedByUs || in.Status == "Paused":
		add("paused", Blocking, Start, "Paused. Start it to continue.")
	}

	downloading := in.Started && !in.complete() && (in.Status == "Downloading" || in.Status == "Stalled" || in.Status == "Fetching metadata" || in.Status == "Errored")
	// A blocking reason above explains everything; swarm and speed details
	// would only distract from it.
	if downloading && !hasSeverity(out, Blocking) {
		if in.Files != nil && in.SkippedFiles != nil && *in.Files > 0 && *in.SkippedFiles >= *in.Files {
			add("all_skipped", Blocking, Files, "Every file is set to Skip, so there is nothing to download.")
		}
		if in.Size == 0 {
			if in.Seeds+in.Peers == 0 {
				add("metadata", Warning, NoAction, "Waiting for the torrent's details (metadata) from peers, and no peers are connected yet.")
			} else {
				add("metadata", Warning, NoAction, "Waiting for the torrent's details (metadata) from the %d connected peers.", in.Seeds+in.Peers)
			}
		}
		if in.AllTrackersFailing {
			add("trackers_failing", Warning, Trackers, "Every tracker is failing, so new peers can only come from DHT and peer exchange.")
		}
		switch {
		case in.Size == 0:
		case in.Seeds == 0 && in.Peers == 0:
			add("no_peers", Warning, Trackers, "No peers are connected%s.", swarmNote(in))
		case in.Seeds == 0 && in.DownRate == 0:
			add("no_seeds", Warning, NoAction, "Connected to %d peers, but none of them has a complete copy%s.", in.Peers, swarmNote(in))
		}
		if in.DownLimit > 0 && in.GlobalDownRate*10 >= in.DownLimit*9 {
			which, why := "The global download limit", ""
			if in.AltLimitsOn {
				which = "The alternative download limit"
				if in.ScheduleActive {
					why = " The schedule switched it on."
				}
			}
			add("speed_limit", Warning, Bandwidth, "%s of %s/s is in use, which caps every torrent.%s", which, bytes(in.DownLimit), why)
		}
		if in.Status == "Stalled" && !hasSeverity(out, Blocking, Warning) {
			add("stalled", Warning, NoAction, "No data has arrived for over a minute, though peers are connected.")
		}
	}

	if !hasSeverity(out, Blocking, Warning, Note) {
		switch {
		case downloading && in.DownRate > 0:
			eta := ""
			if in.ETA != nil {
				eta = fmt.Sprintf("; about %s left", duration(*in.ETA))
			}
			add("downloading", OK, NoAction, "Downloading at %s/s%s.", bytes(in.DownRate), eta)
		case downloading:
			add("downloading", OK, NoAction, "Downloading; waiting for data from peers.")
		case in.UpRate > 0:
			add("seeding", OK, NoAction, "Finished and seeding at %s/s.", bytes(in.UpRate))
		default:
			add("seeding", OK, NoAction, "Finished and seeding; nobody is downloading from it right now.")
		}
	}
	slices.SortStableFunc(out, func(a, b Answer) int { return cmp.Compare(severityRank[a.Severity], severityRank[b.Severity]) })
	return out
}

func hasSeverity(answers []Answer, severities ...Severity) bool {
	return slices.ContainsFunc(answers, func(a Answer) bool { return slices.Contains(severities, a.Severity) })
}

func swarmNote(in Input) string {
	if in.SwarmSeeds == nil || in.SwarmPeers == nil {
		return ""
	}
	switch {
	case *in.SwarmSeeds == 0 && *in.SwarmPeers == 0:
		return "; the trackers report nobody else in the swarm"
	case *in.SwarmSeeds == 0:
		return fmt.Sprintf("; the trackers report no seeds and %d peers in the swarm", *in.SwarmPeers)
	}
	return fmt.Sprintf("; the trackers report %d seeds and %d peers in the swarm", *in.SwarmSeeds, *in.SwarmPeers)
}

// trackerTrouble mirrors docs/spec/status.md: tracker messages aren't errors.
func trackerTrouble(message string) bool {
	return strings.HasPrefix(message, "Tracker:") || strings.HasPrefix(message, "Tracker ") ||
		strings.Contains(message, "tracker") && !strings.Contains(message, "Storage")
}

// bytes formats like the console (web/ui/src/lib/table/format.ts): binary
// units, three significant digits, carrying 1023.6 KiB to "1.00 MiB".
func bytes(n uint64) string {
	units := []string{"B", "KiB", "MiB", "GiB", "TiB", "PiB"}
	value := float64(n)
	unit := 0
	for value >= 1024 && unit < len(units)-1 {
		value /= 1024
		unit++
	}
	if unit == 0 {
		return fmt.Sprintf("%d B", n)
	}
	digits := 2
	if value >= 100 {
		digits = 0
	} else if value >= 10 {
		digits = 1
	}
	text := strconv.FormatFloat(value, 'f', digits, 64)
	if rounded, _ := strconv.ParseFloat(text, 64); rounded >= 1024 && unit < len(units)-1 {
		return "1.00 " + units[unit+1]
	}
	return text + " " + units[unit]
}

// duration formats like the console's ETA: "4m 12s", "5h 03m", "2d 04h".
func duration(seconds uint32) string {
	s := int64(seconds)
	switch {
	case s >= 86400:
		return fmt.Sprintf("%dd %02dh", s/86400, s%86400/3600)
	case s >= 3600:
		return fmt.Sprintf("%dh %02dm", s/3600, s%3600/60)
	case s >= 60:
		return fmt.Sprintf("%dm %02ds", s/60, s%60)
	}
	return fmt.Sprintf("%ds", s)
}
