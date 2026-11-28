package engine

import (
	"bufio"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"time"
)

const (
	GlobalEventLimit  = 10_000
	TorrentEventLimit = 200
)

type EventLevel string

const (
	Info  EventLevel = "info"
	Warn  EventLevel = "warn"
	Error EventLevel = "error"
)

type EventKind string

const (
	EventAdded          EventKind = "added"
	EventRemoved        EventKind = "removed"
	EventStarted        EventKind = "started"
	EventPaused         EventKind = "paused"
	EventCompleted      EventKind = "completed"
	EventErrored        EventKind = "errored"
	EventCheckStarted   EventKind = "check-started"
	EventCheckFinished  EventKind = "check-finished"
	EventStalled        EventKind = "stalled"
	EventMessageChanged EventKind = "message"
	EventCommandFailed  EventKind = "command-failed"
	EventCommandAudit   EventKind = "command-audit"
)

type Event struct {
	Sequence    uint64     `json:"sequence"`
	At          time.Time  `json:"at"`
	Level       EventLevel `json:"level"`
	Kind        EventKind  `json:"kind"`
	Hash        string     `json:"hash,omitempty"`
	Message     string     `json:"message"`
	UserID      string     `json:"userId,omitempty"`
	Action      Action     `json:"action,omitempty"`
	CommandID   uint64     `json:"commandId,omitempty"`
	TargetCount int        `json:"targetCount,omitempty"`
}

type eventRing struct {
	entries []Event
	next    int
}

func (r *eventRing) add(event Event, limit int) {
	if len(r.entries) < limit {
		r.entries = append(r.entries, event)
		return
	}
	r.entries[r.next] = event
	r.next = (r.next + 1) % limit
}

func (r *eventRing) copy() []Event {
	entries := make([]Event, len(r.entries))
	n := copy(entries, r.entries[r.next:])
	copy(entries[n:], r.entries[:r.next])
	return entries
}

type eventLog struct {
	mu       sync.Mutex
	global   eventRing
	torrents map[string]*eventRing
	sequence uint64
	file     *os.File
	encoder  *json.Encoder
	writeErr error
}

func newEventLog() *eventLog {
	return &eventLog{torrents: make(map[string]*eventRing)}
}

func defaultEventPath() (string, error) {
	dir := os.Getenv("XDG_STATE_HOME")
	if !filepath.IsAbs(dir) {
		home, err := os.UserHomeDir()
		if err != nil {
			return "", err
		}
		dir = filepath.Join(home, ".local", "state")
	}
	return filepath.Join(dir, "rstorrent-web", "events.log"), nil
}

func (l *eventLog) open() error {
	path, err := defaultEventPath()
	if err != nil {
		return err
	}
	if err := os.MkdirAll(filepath.Dir(path), 0700); err != nil {
		return err
	}
	file, err := os.OpenFile(path, os.O_RDWR|os.O_CREATE|os.O_APPEND, 0600)
	if err != nil {
		return err
	}
	l.mu.Lock()
	defer l.mu.Unlock()
	if err := l.restore(file); err != nil {
		file.Close()
		return err
	}
	l.file, l.encoder, l.writeErr = file, json.NewEncoder(file), nil
	return nil
}

func (l *eventLog) restore(file *os.File) error {
	restored := newEventLog()
	reader := bufio.NewReader(file)
	var endedWithNewline = true
	for {
		line, err := reader.ReadBytes('\n')
		if len(line) != 0 {
			endedWithNewline = line[len(line)-1] == '\n'
			var event Event
			if json.Unmarshal(line, &event) == nil && event.Sequence > restored.sequence {
				restored.sequence = event.Sequence
				restored.remember(event, event.Hash != "")
			}
		}
		if errors.Is(err, io.EOF) {
			break
		}
		if err != nil {
			return err
		}
	}
	if !endedWithNewline {
		if _, err := file.Write([]byte{'\n'}); err != nil {
			return err
		}
	}
	l.global, l.torrents, l.sequence = restored.global, restored.torrents, restored.sequence
	return nil
}

func (l *eventLog) close() error {
	l.mu.Lock()
	defer l.mu.Unlock()
	if l.file == nil {
		return nil
	}
	err := l.file.Close()
	l.file, l.encoder = nil, nil
	return err
}

func (l *eventLog) events(hash string) []Event {
	l.mu.Lock()
	defer l.mu.Unlock()
	if hash == "" {
		return l.global.copy()
	}
	if entries := l.torrents[hash]; entries != nil {
		return entries.copy()
	}
	return nil
}

func (l *eventLog) add(event Event, retainTorrent bool) (Event, error) {
	l.mu.Lock()
	defer l.mu.Unlock()
	l.sequence++
	event.Sequence = l.sequence
	event.At = event.At.UTC()
	l.remember(event, retainTorrent)
	if l.encoder != nil && l.writeErr == nil {
		if err := l.encoder.Encode(event); err != nil {
			l.writeErr = err
			return event, err
		}
	}
	return event, nil
}

func (l *eventLog) remember(event Event, retainTorrent bool) {
	l.global.add(event, GlobalEventLimit)
	if event.Kind == EventRemoved {
		delete(l.torrents, event.Hash)
		return
	}
	if !retainTorrent {
		return
	}
	entries := l.torrents[event.Hash]
	if entries == nil {
		entries = &eventRing{}
		l.torrents[event.Hash] = entries
	}
	entries.add(event, TorrentEventLimit)
}

func (l *eventLog) pruneTorrents(store *Store) {
	l.mu.Lock()
	defer l.mu.Unlock()
	for hash := range l.torrents {
		if _, known := store.ID(hash); !known {
			delete(l.torrents, hash)
		}
	}
}

// Events returns a copy of the global log for an empty hash, or the selected
// torrent's log, in chronological order.
func (e *Engine) Events(hash string) []Event { return e.events.events(rowHash(hash)) }

// EventFiles marks events from file operations the web server performs.
const EventFiles EventKind = "files"

// Record adds an event that happened outside the polling loop, such as a
// data move, to the torrent's log and the live feed.
func (e *Engine) Record(level EventLevel, hash, userID, message string) {
	e.record(Event{At: time.Now(), Kind: EventFiles, Level: level, Hash: rowHash(hash), Message: message, UserID: userID})
}

func (e *Engine) record(event Event) {
	e.mu.RLock()
	_, known := e.store.ID(event.Hash)
	e.mu.RUnlock()
	event, err := e.events.add(event, known)
	if err != nil {
		e.config.Logger.Error("append rtorrent event log", "error", err)
	}
	e.emit(Update{Event: &event})
}

type eventBefore struct {
	flags  Flags
	status Status
}

func (s *Store) eventBefore(id ID) eventBefore {
	return eventBefore{s.flags[id], s.derived[id].Status}
}

func (s *Store) noteChanges(d *Delta, id ID, before eventBefore, mask Mask, now time.Time) {
	if mask&(FlagsChanged|StatusChanged|Message) == 0 {
		return
	}
	hash := s.static[id].Hash
	after := s.eventBefore(id)
	note := func(kind EventKind, level EventLevel, message string) {
		d.events = append(d.events, Event{At: now, Kind: kind, Level: level, Hash: hash, Message: message})
	}
	if after.flags.Has(Started) && (!before.flags.Has(Started) ||
		after.flags.Has(Transferring) && !before.flags.Has(Transferring)) {
		note(EventStarted, Info, "Torrent started")
	}
	if !before.flags.Has(Complete) && after.flags.Has(Complete) {
		note(EventCompleted, Info, "Download finished")
	}
	if before.flags.Has(Hashing) != after.flags.Has(Hashing) {
		if after.flags.Has(Hashing) {
			note(EventCheckStarted, Info, "Hash check started")
		} else {
			note(EventCheckFinished, Info, "Hash check finished")
		}
	}
	message := strings.TrimSpace(s.messages[id])
	if before.status != after.status {
		switch after.status {
		case Paused:
			note(EventPaused, Info, "Torrent paused")
		case Errored:
			if message == "" {
				note(EventErrored, Error, "Torrent error")
			} else {
				note(EventErrored, Error, message)
			}
		case Stalled:
			note(EventStalled, Warn, "No download traffic for 60 seconds")
		}
	}
	if mask&Message != 0 {
		switch {
		case message == "":
			note(EventMessageChanged, Info, "Torrent message cleared")
		case trackerMessage(message):
			note(EventMessageChanged, Warn, s.messages[id])
		default:
			note(EventMessageChanged, Error, s.messages[id])
		}
	}
}

func (e *Engine) logCommand(report CommandReport) {
	at := time.Now()
	for _, result := range report.Results {
		if result.Error != "" {
			e.record(Event{At: at, Kind: EventCommandFailed, Level: Error, Hash: result.Hash, Message: result.Error,
				UserID: report.UserID, CommandID: report.ID, Action: report.Action})
		}
	}
	e.record(Event{At: at, Kind: EventCommandAudit, Level: Info, Message: fmt.Sprintf("%s requested for %d torrents", report.Action, len(report.Results)),
		UserID: report.UserID, CommandID: report.ID, Action: report.Action, TargetCount: len(report.Results)})
}
