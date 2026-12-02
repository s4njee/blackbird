package qbt

import (
	"testing"

	"blackbird/web/internal/engine"
)

func torrent(status engine.Status, complete bool, flags engine.Flags) engine.Torrent {
	t := engine.Torrent{}
	t.Size, t.Status, t.Flags = 100, status, flags
	if complete {
		t.Completed = 100
	}
	return t
}

func TestStates(t *testing.T) {
	cases := []struct {
		t    engine.Torrent
		want string
	}{
		{torrent(engine.Downloading, false, engine.Started), "downloading"},
		{torrent(engine.Downloading, false, engine.Started|engine.Forced), "forcedDL"},
		{torrent(engine.Stalled, false, engine.Started), "stalledDL"},
		{torrent(engine.FetchingMetadata, false, engine.Started), "metaDL"},
		{torrent(engine.Seeding, true, engine.Started), "stalledUP"},
		{torrent(engine.Paused, false, 0), "stoppedDL"},
		{torrent(engine.CompletedStatus, true, 0), "stoppedUP"},
		{torrent(engine.QueuedStatus, false, 0), "queuedDL"},
		{torrent(engine.QueuedStatus, true, 0), "queuedUP"},
		{torrent(engine.Checking, true, engine.Started), "checkingUP"},
		{torrent(engine.Errored, false, 0), "error"},
	}
	uploading := torrent(engine.Seeding, true, engine.Started)
	uploading.UpRate = 10
	cases = append(cases, struct {
		t    engine.Torrent
		want string
	}{uploading, "uploading"})
	missing := torrent(engine.Errored, true, 0)
	missing.Message = "Download registered as completed, but hash check returned unfinished chunks."
	cases = append(cases, struct {
		t    engine.Torrent
		want string
	}{missing, "missingFiles"})
	for _, c := range cases {
		if got := State(c.t); got != c.want {
			t.Errorf("%v: %s, want %s", c.t.Status, got, c.want)
		}
	}
}

func TestFilters(t *testing.T) {
	seeding := torrent(engine.Seeding, true, engine.Started)
	stopped := torrent(engine.Paused, false, 0)
	for filter, want := range map[string][2]bool{
		"all": {true, true}, "seeding": {true, false}, "completed": {true, false}, "stopped": {false, true},
		"paused": {false, true}, "running": {true, false}, "downloading": {false, false}, "stalled_uploading": {true, false},
	} {
		a, _ := Filter(seeding, filter)
		b, _ := Filter(stopped, filter)
		if a != want[0] || b != want[1] {
			t.Errorf("%s: seeding %v stopped %v", filter, a, b)
		}
	}
	if _, ok := Filter(seeding, "bogus"); ok {
		t.Fatal("unknown filter accepted")
	}
}

func TestPathsAndLists(t *testing.T) {
	single := engine.Torrent{}
	single.Directory, single.Name = "/data/tv", "episode.mkv"
	if save, content := Paths(single); save != "/data/tv" || content != "/data/tv/episode.mkv" {
		t.Fatalf("single %s %s", save, content)
	}
	multi := single
	multi.Directory, multi.Name, multi.Flags = "/data/tv/Show S01", "Show S01", engine.MultiFile
	if save, content := Paths(multi); save != "/data/tv" || content != "/data/tv/Show S01" {
		t.Fatalf("multi %s %s", save, content)
	}
	multi.Hash, multi.TrackerURLs = "ABCDEF0123456789ABCDEF0123456789ABCDEF01", "http://t.invalid/announce|"
	if m := Magnet(multi); m != "magnet:?xt=urn:btih:abcdef0123456789abcdef0123456789abcdef01&dn=Show+S01&tr=http%3A%2F%2Ft.invalid%2Fannounce" {
		t.Fatalf("magnet %s", m)
	}
	if got := SplitList(" a, b ,,c", ","); len(got) != 3 || got[2] != "c" {
		t.Fatalf("split %q", got)
	}
	list := []map[string]any{{"name": "b", "size": int64(2)}, {"name": "A", "size": int64(3)}}
	Sort(list, "name", false)
	if list[0]["name"] != "A" {
		t.Fatalf("sort by name %v", list)
	}
	Sort(list, "size", true)
	if list[0]["size"] != int64(3) {
		t.Fatalf("sort by size desc %v", list)
	}
	if TrackerStatus(false, 1, 0) != 0 || TrackerStatus(true, 0, 3) != 4 || TrackerStatus(true, 1, 0) != 2 || TrackerStatus(true, 0, 0) != 1 {
		t.Fatal("tracker statuses")
	}
}
