package accounting

import (
	"os"
	"path/filepath"
	"testing"
	"time"
)

func mustRecord(t *testing.T, l *Ledger, at time.Time, key string, counts *Bytes, rows []Torrent) {
	t.Helper()
	if err := l.Record(Sample{at, key, counts, rows}); err != nil {
		t.Fatal(err)
	}
}

func TestCheckpointsPersistAndSeparateGlobalFromEstimatedAttribution(t *testing.T) {
	path := filepath.Join(t.TempDir(), "traffic.json")
	l := Open(path, "test")
	at := time.Date(2026, 12, 5, 23, 59, 30, 0, time.UTC)
	row := Torrent{Hash: "a", Name: "Episode", Label: "TV", Tracker: TrackerHost("https://user:pass@Tracker.EXAMPLE.:443/path?passkey=obs|https://second.example/x|"), Loaded: 1, Counters: Bytes{20, 8}}
	if row.Tracker != "tracker.example" {
		t.Fatalf("primary tracker = %q", row.Tracker)
	}
	mustRecord(t, l, at, "instance:a", &Bytes{1000, 600}, []Torrent{row})
	if got := l.History(HistoryQuery{Limit: 10}); got.Total != 0 {
		t.Fatalf("baseline invented events: %+v", got)
	}
	row.Counters = Bytes{80, 10}
	mustRecord(t, l, at.Add(time.Minute), "instance:a", &Bytes{1120, 620}, []Torrent{row})
	l = Open(path, "test")
	day := l.Traffic(TrafficQuery{Period: "day", Group: "total"})
	if len(day.Rows) != 2 || day.Rows[0].Period != "2026-12-06" || day.Rows[0].Downloaded != 60 || day.Rows[1].Downloaded != 60 || day.Rows[0].Uploaded != 10 {
		t.Fatalf("midnight split %+v", day.Rows)
	}
	row.Label = "TV moved"
	row.Counters = Bytes{100, 11}
	mustRecord(t, l, at.Add(90*time.Second), "instance:a", &Bytes{1140, 630}, []Torrent{row})
	byLabel := l.Traffic(TrafficQuery{Period: "month", Group: "label"})
	if len(byLabel.Groups) != 2 || byLabel.Groups[0].Name != "TV" || byLabel.Groups[0].Downloaded != 60 || byLabel.Groups[1].Downloaded != 20 {
		t.Fatalf("label edits changed history: %+v", byLabel.Groups)
	}
	series := l.Traffic(TrafficQuery{Period: "year", Group: "tracker"})
	if len(series.Groups) != 1 || series.Groups[0].Downloaded != 80 || series.Groups[0].Name != "tracker.example" {
		t.Fatalf("tracker estimates %+v", series.Groups)
	}
	row.Counters = Bytes{8000, 9000}
	row.Loaded = 2
	mustRecord(t, l, at.Add(120*time.Second), "instance:restart", &Bytes{92000, 20000}, []Torrent{row})
	mustRecord(t, l, at.Add(300*time.Second), "instance:restart", &Bytes{94000, 21000}, nil)
	mustRecord(t, l, at.Add(330*time.Second), "instance:restart", &Bytes{94080, 21020}, nil)
	year := l.Traffic(TrafficQuery{Period: "year", Group: "total"})
	if len(year.Rows) != 1 || year.Rows[0].Downloaded != 220 || year.Rows[0].Uploaded != 50 {
		t.Fatalf("restart/gap inserted bytes: %+v", year.Rows)
	}
	if history := l.History(HistoryQuery{Limit: 10}); history.Total != 0 {
		t.Fatalf("restart or missing inventory fabricated events: %+v", history.Entries)
	}
}

func TestLifecycleRemovalKeepsMetadataAndCompletionIsOncePerLifetime(t *testing.T) {
	l := Open(filepath.Join(t.TempDir(), "activity.json"), "alpha")
	at := time.Date(2026, 12, 5, 18, 0, 0, 0, time.UTC)
	row := Torrent{Hash: "A", Name: "=episode", Label: "Original", Tracker: "tracker.example", Loaded: 1}
	mustRecord(t, l, at, "same", nil, []Torrent{})
	mustRecord(t, l, at.Add(time.Second), "same", nil, []Torrent{row})
	row.Label = "Final"
	row.Complete = true
	mustRecord(t, l, at.Add(2*time.Second), "same", nil, []Torrent{row})
	row.Complete = false
	mustRecord(t, l, at.Add(3*time.Second), "same", nil, []Torrent{row})
	row.Complete = true
	mustRecord(t, l, at.Add(4*time.Second), "same", nil, []Torrent{row})
	mustRecord(t, l, at.Add(5*time.Second), "same", nil, []Torrent{})
	l = Open(l.path, "alpha")
	got := l.History(HistoryQuery{Limit: 10})
	if got.Total != 3 || got.Entries[0].Kind != "removed" || got.Entries[0].Label != "Final" || got.Entries[1].Kind != "completed" || got.Entries[2].Label != "Original" {
		t.Fatalf("history %+v", got.Entries)
	}
	label := "Original"
	if original := l.History(HistoryQuery{Limit: 1, Label: &label}); original.Total != 1 || len(original.Entries) != 1 {
		t.Fatalf("label filter %+v", original)
	}
	if SafeCSV(got.Entries[0].Name) != "'=episode" {
		t.Fatal("CSV formula left active")
	}
}

func TestLongPeriodRollupsOutliveDailyAndCorruptFileIsNotOverwritten(t *testing.T) {
	path := filepath.Join(t.TempDir(), "activity.json")
	l := Open(path, "alpha")
	at := time.Date(2025, 1, 2, 0, 0, 0, 0, time.UTC)
	mustRecord(t, l, at, "same", &Bytes{100, 100}, nil)
	mustRecord(t, l, at.Add(time.Minute), "same", &Bytes{500, 300}, nil)
	mustRecord(t, l, at.AddDate(1, 3, 0), "same", &Bytes{600, 500}, nil)
	if len(l.Traffic(TrafficQuery{Period: "day", Group: "total"}).Rows) != 0 || len(l.Traffic(TrafficQuery{Period: "month", Group: "total"}).Rows) != 1 {
		t.Fatal("pruning old daily data should retain the monthly rollup")
	}
	if err := os.WriteFile(path, []byte("broken"), 0600); err != nil {
		t.Fatal(err)
	}
	l = Open(path, "alpha")
	if err := l.Record(Sample{At: at, Global: &Bytes{}}); err == nil {
		t.Fatal("expected a load failure")
	}
	if got, _ := os.ReadFile(path); string(got) != "broken" {
		t.Fatal("corrupt file was silently replaced")
	}
}
