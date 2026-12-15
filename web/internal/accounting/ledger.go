// Package accounting records observed activity independently of the live rate history.
package accounting

import (
	"cmp"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"math"
	"net/url"
	"os"
	"path/filepath"
	"slices"
	"strconv"
	"strings"
	"sync"
	"time"

	"blackbird/web/protocol"
)

const (
	MaxGap       = 2 * time.Minute
	HistoryLimit = 10_000
	groupLimit   = 256
	other        = "\x00other"
)

type Bytes struct {
	Down uint64 `json:"down"`
	Up   uint64 `json:"up"`
}

func (b Bytes) Add(d Bytes) Bytes {
	sum := func(a, b uint64) uint64 {
		if math.MaxUint64-a < b {
			return math.MaxUint64
		}
		return a + b
	}
	return Bytes{sum(b.Down, d.Down), sum(b.Up, d.Up)}
}
func (b Bytes) Delta(prev Bytes) Bytes {
	// Either direction can reset independently. Do not credit the new baseline.
	var d Bytes
	if b.Down >= prev.Down {
		d.Down = b.Down - prev.Down
	}
	if b.Up >= prev.Up {
		d.Up = b.Up - prev.Up
	}
	return d
}

type Torrent struct {
	Hash     string `json:"hash"`
	Name     string `json:"name"`
	Label    string `json:"label"`
	Tracker  string `json:"tracker"`
	Loaded   int64  `json:"loaded"`
	Complete bool   `json:"complete"`
	Finished bool   `json:"finished"` // sticky within a torrent's observed lifetime
	Counters Bytes  `json:"counters"`
}

type Sample struct {
	At       time.Time
	Process  string    // daemon PID, or a collector-local identity if unavailable
	Global   *Bytes    // nil for missing/faulted counters, not zero
	Torrents []Torrent // non-nil is a successful full inventory (even when empty)
}

type checkpoint struct {
	At      int64  `json:"at"`
	Process string `json:"process"`
	Bytes   Bytes  `json:"bytes"`
}

type bucket struct {
	Global   Bytes            `json:"global"`
	Labels   map[string]Bytes `json:"labels,omitempty"`
	Trackers map[string]Bytes `json:"trackers,omitempty"`
}

type state struct {
	Since     int64                      `json:"since"`
	Last      int64                      `json:"last"`
	Global    checkpoint                 `json:"global"`
	Inventory checkpoint                 `json:"inventory"`
	Torrents  map[string]Torrent         `json:"torrents"`
	Buckets   map[string]*bucket         `json:"buckets"` // YYYY, YYYY-MM or YYYY-MM-DD
	Events    []protocol.TorrentActivity `json:"events"`
}

type fileData struct {
	Version int    `json:"version"`
	Daemon  string `json:"daemon"`
	State   state  `json:"state"`
}

type Ledger struct {
	mu       sync.Mutex
	path     string
	key      string
	data     state
	loadErr  error
	writeErr error
}

func Open(path, key string) *Ledger {
	l := &Ledger{path: path, key: key}
	if path == "" {
		return l
	}
	payload, err := os.ReadFile(path)
	if errors.Is(err, os.ErrNotExist) {
		return l
	}
	if err != nil {
		l.loadErr = err
		return l
	}
	var saved fileData
	if err := json.Unmarshal(payload, &saved); err != nil || saved.Version != 1 {
		l.loadErr = errors.New("activity file is unreadable or has an unsupported format")
		return l
	}
	if saved.Daemon != key {
		l.loadErr = errors.New("activity file belongs to another daemon")
		return l
	}
	l.data = saved.State
	return l
}

func isContinuous(prev checkpoint, now int64, process string) bool {
	return process != "" && prev.Process == process && prev.At > 0 && now > prev.At && now-prev.At <= int64(MaxGap/time.Second)
}

func (l *Ledger) Record(sample Sample) error {
	l.mu.Lock()
	defer l.mu.Unlock()
	if l.loadErr != nil {
		return l.loadErr
	}
	at := sample.At.Unix()
	if at <= l.data.Last || (sample.Global == nil && sample.Torrents == nil) {
		return nil
	}
	if l.data.Since == 0 {
		l.data.Since = at
	}
	l.data.Last = at
	if sample.Global != nil {
		if before := l.data.Global; isContinuous(before, at, sample.Process) {
			l.credit(before.At, at, sample.Global.Delta(before.Bytes), nil)
		}
		l.data.Global = checkpoint{At: at, Process: sample.Process, Bytes: *sample.Global}
	}
	if sample.Torrents != nil {
		previous := l.data.Inventory
		old := l.data.Torrents
		fresh := make(map[string]Torrent, len(sample.Torrents))
		sameProcess := sample.Process != "" && sample.Process == previous.Process
		for _, item := range sample.Torrents {
			if item.Hash == "" {
				continue
			}
			if _, exists := fresh[item.Hash]; exists {
				continue
			}
			prev, exists := old[item.Hash]
			reloaded := exists && sameProcess && prev.Loaded != 0 && item.Loaded != 0 && prev.Loaded != item.Loaded
			switch {
			case previous.At == 0:
				item.Finished = item.Complete // inventory baseline, not historical activity
			case !exists || reloaded:
				if reloaded {
					l.event(at, "removed", prev)
				}
				l.event(at, "added", item)
				item.Finished = item.Complete
			default:
				item.Finished = prev.Finished || item.Complete
				if !prev.Finished && item.Complete {
					l.event(at, "completed", item)
				}
				if isContinuous(previous, at, sample.Process) {
					l.credit(previous.At, at, item.Counters.Delta(prev.Counters), &item)
				}
			}
			fresh[item.Hash] = item
		}
		for hash, item := range old {
			if _, present := fresh[hash]; !present {
				l.event(at, "removed", item)
			}
		}
		l.data.Torrents = fresh
		l.data.Inventory = checkpoint{At: at, Process: sample.Process}
	}
	l.prune(sample.At.UTC())
	l.writeErr = l.save()
	return l.writeErr
}

func (l *Ledger) event(at int64, kind string, item Torrent) {
	l.data.Events = append(l.data.Events, protocol.TorrentActivity{
		At: time.Unix(at, 0).UTC(), Kind: kind, Hash: item.Hash, Name: item.Name, Label: item.Label, Tracker: item.Tracker,
	})
}

func day(t time.Time) string { return t.UTC().Format("2006-01-02") }

// Split only at UTC midnight. The remainder stays with the later day, so
// daily pieces and coarser rollups sum to the original observed delta exactly.
func (l *Ledger) credit(from, to int64, delta Bytes, item *Torrent) {
	if delta == (Bytes{}) {
		return
	}
	start, end := time.Unix(from, 0).UTC(), time.Unix(to, 0).UTC()
	boundary := start.Truncate(24 * time.Hour).Add(24 * time.Hour).Unix()
	if boundary > from && boundary < to {
		n, d := uint64(boundary-from), uint64(to-from)
		share := func(bytes uint64) uint64 { return bytes/d*n + bytes%d*n/d }
		first := Bytes{share(delta.Down), share(delta.Up)}
		l.add(day(start), first, item)
		l.add(day(end), Bytes{delta.Down - first.Down, delta.Up - first.Up}, item)
		return
	}
	// An interval ending exactly at midnight belongs to the day it covered.
	l.add(day(time.Unix(to-1, 0)), delta, item)
}

func (l *Ledger) add(date string, delta Bytes, item *Torrent) {
	if delta == (Bytes{}) {
		return
	}
	if l.data.Buckets == nil {
		l.data.Buckets = make(map[string]*bucket)
	}
	for _, key := range []string{date, date[:7], date[:4]} {
		b := l.data.Buckets[key]
		if b == nil {
			b = &bucket{}
			l.data.Buckets[key] = b
		}
		if item == nil {
			b.Global = b.Global.Add(delta)
			continue
		}
		addGroup(&b.Labels, item.Label, delta)
		addGroup(&b.Trackers, item.Tracker, delta)
	}
}

func addGroup(groups *map[string]Bytes, key string, delta Bytes) {
	if *groups == nil {
		*groups = make(map[string]Bytes)
	}
	if _, exists := (*groups)[key]; !exists && len(*groups) >= groupLimit-1 {
		key = other
	}
	(*groups)[key] = (*groups)[key].Add(delta)
}

func (l *Ledger) prune(now time.Time) {
	dayCut := day(now.AddDate(0, 0, -399))
	monthCut := day(now.AddDate(0, -59, 0))[:7]
	yearCut := strconv.Itoa(now.Year() - 9)
	for key := range l.data.Buckets {
		if (len(key) == 10 && key < dayCut) || (len(key) == 7 && key < monthCut) || (len(key) == 4 && key < yearCut) {
			delete(l.data.Buckets, key)
		}
	}
	cut := now.AddDate(-2, 0, 0)
	i := 0
	for i < len(l.data.Events) && l.data.Events[i].At.Before(cut) {
		i++
	}
	i = max(i, len(l.data.Events)-HistoryLimit)
	if i > 0 {
		l.data.Events = slices.Delete(l.data.Events, 0, i)
	}
}

func (l *Ledger) save() error {
	if l.path == "" {
		return nil
	}
	if err := os.MkdirAll(filepath.Dir(l.path), 0700); err != nil {
		return err
	}
	f, err := os.CreateTemp(filepath.Dir(l.path), ".blackbird-activity-*")
	if err != nil {
		return err
	}
	defer os.Remove(f.Name())
	if err := json.NewEncoder(f).Encode(fileData{1, l.key, l.data}); err != nil {
		f.Close()
		return err
	}
	if err := errors.Join(f.Sync(), f.Close()); err != nil {
		return err
	}
	if err := os.Rename(f.Name(), l.path); err != nil {
		return err
	}
	dir, err := os.Open(filepath.Dir(l.path))
	if err != nil {
		return err
	}
	return errors.Join(dir.Sync(), dir.Close())
}

// TrackerHost attributes a torrent to only its first tracker. Paths, userinfo,
// query tokens, source ports and alternate trackers never enter accounting.
func TrackerHost(first string) string {
	first, _, _ = strings.Cut(first, "|")
	u, err := url.Parse(strings.TrimSpace(first))
	if err != nil || u.Scheme == "" {
		return ""
	}
	return strings.TrimSuffix(strings.ToLower(u.Hostname()), ".")
}

type TrafficQuery struct {
	Period, Group, From, To string
	Key                     *string
}
type HistoryQuery struct {
	Kind, Search   string
	Label, Tracker *string
	Offset, Limit  int
}

func DecodeKey(raw string) (*string, error) {
	data, err := base64.RawURLEncoding.DecodeString(raw)
	key := string(data)
	return &key, err
}

func (l *Ledger) status() protocol.AccountingStatus {
	s := protocol.AccountingStatus{Retained: l.loadErr == nil && l.writeErr == nil}
	if l.data.Since != 0 {
		at := time.Unix(l.data.Since, 0).UTC()
		s.Since = &at
	}
	if l.data.Last != 0 {
		at := time.Unix(l.data.Last, 0).UTC()
		s.Updated = &at
	}
	if l.loadErr != nil {
		s.Problem = "Existing activity could not be opened. It was not overwritten."
	}
	if l.writeErr != nil {
		s.Problem = "Recent activity could not be saved. Check storage permissions and free space."
	}
	return s
}

func KeyLabel(key, group string) string {
	if key == other {
		return "Other (bucket limit)"
	}
	if key != "" {
		return key
	}
	if group == "tracker" {
		return "Unknown"
	}
	return "Unlabeled"
}

func (l *Ledger) Traffic(q TrafficQuery) protocol.TrafficReport {
	l.mu.Lock()
	defer l.mu.Unlock()
	result := protocol.TrafficReport{AccountingStatus: l.status(), Rows: []protocol.TrafficRow{}, Groups: []protocol.TrafficGroup{}, Group: q.Group, Period: q.Period}
	width := map[string]int{"day": 10, "month": 7, "year": 4}[q.Period]
	groups := map[string]Bytes{}
	for date, b := range l.data.Buckets {
		if len(date) != width || (q.From != "" && date < q.From) || (q.To != "" && date > q.To) {
			continue
		}
		var bytes Bytes
		if q.Group == "total" {
			bytes = b.Global
		} else {
			rows := b.Labels
			if q.Group == "tracker" {
				rows = b.Trackers
			}
			for key, delta := range rows {
				groups[key] = groups[key].Add(delta)
				if q.Key == nil || *q.Key == key {
					bytes = bytes.Add(delta)
				}
			}
		}
		if bytes != (Bytes{}) {
			result.Rows = append(result.Rows, protocol.TrafficRow{Period: date, Downloaded: bytes.Down, Uploaded: bytes.Up})
		}
	}
	result.Filtered = q.Group != "total" && q.Key != nil
	slices.SortFunc(result.Rows, func(a, b protocol.TrafficRow) int { return cmp.Compare(b.Period, a.Period) })
	for key, bytes := range groups {
		id := base64.RawURLEncoding.EncodeToString([]byte(key))
		result.Groups = append(result.Groups, protocol.TrafficGroup{Key: id, Name: KeyLabel(key, q.Group), Downloaded: bytes.Down, Uploaded: bytes.Up})
	}
	slices.SortFunc(result.Groups, func(a, b protocol.TrafficGroup) int {
		if n := cmp.Compare(b.Downloaded+b.Uploaded, a.Downloaded+a.Uploaded); n != 0 {
			return n
		}
		return cmp.Compare(a.Name, b.Name)
	})
	return result
}

type TrafficRecord struct {
	Period, Name string
	Bytes        Bytes
}

// TrafficRecords retains each group when exporting an unfiltered breakdown.
func (l *Ledger) TrafficRecords(q TrafficQuery) []TrafficRecord {
	l.mu.Lock()
	defer l.mu.Unlock()
	var rows []TrafficRecord
	width := map[string]int{"day": 10, "month": 7, "year": 4}[q.Period]
	for date, b := range l.data.Buckets {
		if len(date) != width || (q.From != "" && date < q.From) || (q.To != "" && date > q.To) {
			continue
		}
		if q.Group == "total" {
			if b.Global != (Bytes{}) {
				rows = append(rows, TrafficRecord{Period: date, Bytes: b.Global})
			}
			continue
		}
		groups := b.Labels
		if q.Group == "tracker" {
			groups = b.Trackers
		}
		for key, bytes := range groups {
			if q.Key == nil || *q.Key == key {
				rows = append(rows, TrafficRecord{date, KeyLabel(key, q.Group), bytes})
			}
		}
	}
	slices.SortFunc(rows, func(a, b TrafficRecord) int {
		if n := cmp.Compare(b.Period, a.Period); n != 0 {
			return n
		}
		return cmp.Compare(a.Name, b.Name)
	})
	return rows
}

func (l *Ledger) History(q HistoryQuery) protocol.TorrentHistory {
	l.mu.Lock()
	defer l.mu.Unlock()
	res := protocol.TorrentHistory{AccountingStatus: l.status(), Entries: []protocol.TorrentActivity{}, Labels: []string{}, Trackers: []string{}}
	labels, trackers := map[string]bool{}, map[string]bool{}
	for i := len(l.data.Events) - 1; i >= 0; i-- {
		entry := l.data.Events[i]
		labels[entry.Label] = true
		trackers[entry.Tracker] = true
		if (q.Kind != "" && entry.Kind != q.Kind) || (q.Label != nil && entry.Label != *q.Label) || (q.Tracker != nil && entry.Tracker != *q.Tracker) ||
			(q.Search != "" && !strings.Contains(strings.ToLower(entry.Name+" "+entry.Hash), q.Search)) {
			continue
		}
		if res.Total >= q.Offset && len(res.Entries) < q.Limit {
			res.Entries = append(res.Entries, entry)
		}
		res.Total++
	}
	for key := range labels {
		res.Labels = append(res.Labels, key)
	}
	for key := range trackers {
		res.Trackers = append(res.Trackers, key)
	}
	slices.Sort(res.Labels)
	slices.Sort(res.Trackers)
	return res
}

func ValidatePeriod(period, value string) error {
	layout := map[string]string{"day": "2006-01-02", "month": "2006-01", "year": "2006"}[period]
	if layout == "" {
		return errors.New("period must be day, month, or year")
	}
	if value == "" {
		return nil
	}
	if _, err := time.Parse(layout, value); err != nil {
		return fmt.Errorf("date must use %s", layout)
	}
	return nil
}

// SafeCSV protects spreadsheet applications interpreting text as formulas.
func SafeCSV(raw string) string {
	if trimmed := strings.TrimLeft(raw, " \r\n\t"); trimmed != "" && strings.ContainsRune("=+-@", rune(trimmed[0])) {
		return "'" + raw
	}
	if strings.HasPrefix(raw, "\t") || strings.HasPrefix(raw, "\r") || strings.HasPrefix(raw, "\n") {
		return "'" + raw
	}
	return raw
}
