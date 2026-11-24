package engine

import (
	"bufio"
	"encoding/json"
	"os"
	"path/filepath"
	"slices"
	"testing"
	"time"
)

func TestEventLogTransitions(t *testing.T) {
	e := newEngine(nil, Config{})
	e.applySlim(nil, Full)
	row := SlimRow{Hash: "A"}
	e.applySlim([]SlimRow{row}, Full)
	row.Flags = Started | Open | Transferring
	e.applySlim([]SlimRow{row}, Subset)
	row.Flags |= Hashing
	e.applySlim([]SlimRow{row}, Subset)
	row.Flags &^= Hashing
	e.applySlim([]SlimRow{row}, Subset)
	row.Message = "Tracker: temporarily unavailable"
	e.applySlim([]SlimRow{row}, Subset)
	row.Message = "Storage failure"
	e.applySlim([]SlimRow{row}, Subset)
	row.Message = ""
	row.Flags &^= Transferring
	e.applySlim([]SlimRow{row}, Subset)
	row.Flags |= Complete
	e.applySlim([]SlimRow{row}, Subset)

	events := e.Events("a")
	want := []EventKind{
		EventAdded, EventStarted, EventCheckStarted, EventCheckFinished, EventMessageChanged,
		EventErrored, EventMessageChanged, EventPaused, EventMessageChanged, EventCompleted,
	}
	got := make([]EventKind, 0, len(events))
	for _, event := range events {
		got = append(got, event.Kind)
	}
	if !slices.Equal(got, want) {
		t.Fatalf("events %v, want %v", got, want)
	}
	if events[4].Level != Warn || events[5].Level != Error || events[8].Level != Info {
		t.Fatalf("levels for tracker and daemon messages: %+v", events)
	}
	e.applySlim(nil, Full)
	if e.Events("A") != nil {
		t.Fatal("removed torrent retained its private log")
	}
	if global := e.Events(""); len(global) != len(want)+1 || global[len(global)-1].Kind != EventRemoved {
		t.Fatalf("global log: %+v", global)
	}
}

func TestEventLogBoundsAndCopy(t *testing.T) {
	log := newEventLog()
	event := Event{At: time.Now(), Hash: "A", Level: Info, Kind: EventMessageChanged, Message: "test event"}
	for range TorrentEventLimit + 3 {
		if _, err := log.add(event, true); err != nil {
			t.Fatal(err)
		}
	}
	others := Event{At: time.Now(), Level: Info, Kind: EventCommandAudit}
	for range GlobalEventLimit + 2 {
		if _, err := log.add(others, false); err != nil {
			t.Fatal(err)
		}
	}
	global, torrent := log.events(""), log.events("A")
	if len(global) != GlobalEventLimit || global[0].Sequence != TorrentEventLimit+6 {
		t.Fatalf("global bounds: len %d, first %d", len(global), global[0].Sequence)
	}
	if len(torrent) != TorrentEventLimit || torrent[0].Sequence != 4 || torrent[len(torrent)-1].Sequence != TorrentEventLimit+3 {
		t.Fatalf("per-torrent bounds: len %d, first %d", len(torrent), torrent[0].Sequence)
	}
	torrent[0].Message = "changed"
	if log.events("A")[0].Message != event.Message {
		t.Fatal("copy aliases the ring")
	}
}

func TestEventLogPersistence(t *testing.T) {
	state := t.TempDir()
	t.Setenv("XDG_STATE_HOME", state)
	path := filepath.Join(state, "rstorrent-web", "events.log")
	log := newEventLog()
	if err := log.open(); err != nil {
		t.Fatal(err)
	}
	event := Event{At: time.Unix(3600, 2), Hash: "A", Level: Warn, Kind: EventMessageChanged, Message: "multi-line\nmessage"}
	written, err := log.add(event, true)
	if err != nil {
		t.Fatal(err)
	}
	if err := log.close(); err != nil {
		t.Fatal(err)
	}
	file, err := os.OpenFile(path, os.O_WRONLY|os.O_APPEND, 0600)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := file.WriteString("{"); err != nil {
		t.Fatal(err)
	}
	if err := file.Close(); err != nil {
		t.Fatal(err)
	}
	reopened := newEventLog()
	if err := reopened.open(); err != nil {
		t.Fatal(err)
	}
	if events := reopened.events("A"); !slices.Equal(events, []Event{written}) {
		t.Fatalf("restored log: %+v", events)
	}
	next, err := reopened.add(event, true)
	if err != nil || next.Sequence != written.Sequence+1 {
		t.Fatalf("append after reopen: %+v, %v", next, err)
	}
	if err := reopened.close(); err != nil {
		t.Fatal(err)
	}
	file, err = os.Open(path)
	if err != nil {
		t.Fatal(err)
	}
	defer file.Close()
	scanner := bufio.NewScanner(file)
	var events []Event
	for scanner.Scan() {
		var persisted Event
		if json.Unmarshal(scanner.Bytes(), &persisted) == nil {
			events = append(events, persisted)
		}
	}
	if scanner.Err() != nil || !slices.Equal(events, []Event{written, next}) {
		t.Fatalf("JSON-lines output: %+v, %v", events, scanner.Err())
	}
}
