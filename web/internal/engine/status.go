package engine

import (
	"strings"
	"time"
)

type Status uint8

const (
	Paused Status = iota
	Checking
	Errored
	Seeding
	FetchingMetadata
	Stalled
	Downloading
	QueuedStatus
	CompletedStatus
	statusCount
)

var statusNames = [...]string{
	"Paused", "Checking", "Errored", "Seeding", "Fetching metadata",
	"Stalled", "Downloading", "Queued", "Completed",
}

func (s Status) String() string {
	if s >= statusCount {
		return "Unknown"
	}
	return statusNames[s]
}

func (s Status) MarshalText() ([]byte, error) { return []byte(s.String()), nil }

const stallAfter = time.Minute

func downloading(flags Flags) bool {
	return flags.Has(Started|Transferring) && !flags.Has(Complete)
}

func statusFor(flags Flags, size uint64, message string, blocked bool, stalled bool) Status {
	if flags.Has(Hashing) {
		return Checking
	}
	message = strings.TrimSpace(message)
	trackerTrouble := trackerMessage(message)
	switch {
	case message != "" && !trackerTrouble:
		return Errored
	case downloading(flags) && trackerTrouble && blocked:
		return Errored
	case flags.Has(Started | Transferring | Complete):
		return Seeding
	case downloading(flags) && size == 0:
		return FetchingMetadata
	case downloading(flags) && stalled:
		return Stalled
	case downloading(flags):
		return Downloading
	case !flags.Has(Started) && flags.Has(Queued):
		return QueuedStatus
	case !flags.Has(Started) && flags.Has(Complete):
		return CompletedStatus
	default:
		return Paused
	}
}

func trackerMessage(message string) bool {
	return strings.HasPrefix(message, "Tracker:") || strings.HasPrefix(message, "Tracker ") ||
		strings.Contains(message, "tracker") && !strings.Contains(message, "Storage")
}

// TrackerTrouble reports whether a daemon message is about trackers rather
// than a real error (docs/spec/status.md), for the Why? rules.
func TrackerTrouble(message string) bool { return trackerMessage(strings.TrimSpace(message)) }
