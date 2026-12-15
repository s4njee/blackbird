package api

import (
	"context"
	"encoding/json"
	"strings"
	"testing"
	"time"

	"blackbird/web/internal/engine"
	"blackbird/web/internal/torrentfile"
	"blackbird/web/protocol"
)

func TestTransferScheduleHoldsStartsAndRespectsManualStop(t *testing.T) {
	h := newHarness(t, 30, nil)
	apply := func(mode engine.ScheduleMode) {
		t.Helper()
		schedule := protocol.TransferSchedule{Enabled: true, Timezone: "UTC", Hours: make([]string, 168)}
		for i := range schedule.Hours {
			schedule.Hours[i] = string(mode)
		}
		body, _ := json.Marshal(schedule)
		got := h.put("/api/v1/transfer-schedule", string(body))
		if got.status != 200 {
			t.Fatalf("Save %s: %d %s", mode, got.status, got.body)
		}
		conforms(t, "TransferScheduleStatus", got.body)
		var status protocol.TransferScheduleStatus
		got.decode(t, &status)
		if status.Active != string(mode) {
			t.Fatalf("active = %q", status.Active)
		}
	}
	var download, seed string
	for _, row := range h.server.source.Snapshot().Rows {
		if !row.Flags.Has(engine.Transferring) {
			continue
		}
		if row.Flags.Has(engine.Complete) {
			seed = row.Hash
		} else {
			download = row.Hash
		}
	}
	if download == "" || seed == "" {
		t.Fatal("fixture needs a running download and seed")
	}
	client, err := h.server.daemon.Client(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	marker := func(hash string) string {
		v, err := client.Call(context.Background(), "d.custom", hash, engine.ScheduleHoldKey)
		if err != nil {
			t.Fatal(err)
		}
		value, _ := v.(string)
		return value
	}
	apply(engine.ScheduleSeed)
	waitScheduledRow(t, h, download, func(row engine.Torrent) bool { return !row.Flags.Has(engine.Started) })
	if !h.waitTorrent(seed).Flags.Has(engine.Started) || marker(download) != "1" {
		t.Fatal("seeding-only should hold downloads and leave seeds alone")
	}

	data := torrentBytes(t, "scheduled-drop", 2000)
	info, _ := torrentfile.Parse(data)
	got := addResult(t, h.upload(`{}`, map[string][]byte{"scheduled-drop.torrent": data}))
	if len(got.Accepted) != 1 || h.waitTorrent(info.Hash).Flags.Has(engine.Started) || marker(info.Hash) != "1" {
		t.Fatalf("new downloads must wait without starting: %+v", got)
	}

	apply(engine.SchedulePause)
	waitScheduledRow(t, h, seed, func(row engine.Torrent) bool { return !row.Flags.Has(engine.Started) })
	if marker(seed) != "1" {
		t.Fatal("pause-all did not hold the seed")
	}
	if got := h.post("/api/v1/torrents/actions", `{"action":"stop","hashes":["`+download+`"]}`); got.status != 200 {
		t.Fatalf("manual stop = %d %s", got.status, got.body)
	}
	if marker(download) != "" {
		t.Fatal("a manual stop must cancel the schedule hold")
	}

	apply(engine.ScheduleNormal)
	waitScheduledRow(t, h, info.Hash, func(row engine.Torrent) bool { return row.Flags.Has(engine.Started) })
	waitScheduledRow(t, h, seed, func(row engine.Torrent) bool { return row.Flags.Has(engine.Started) })
	if h.waitTorrent(download).Flags.Has(engine.Started) {
		t.Fatal("the schedule resumed a manually stopped torrent")
	}
	saved, err := openState(h.server.state.path)
	if err != nil || saved.data.TransferSchedule == nil || saved.data.TransferSchedule.Hours[0] != "normal" {
		t.Fatalf("weekly plan was not persisted: %v", err)
	}
	if reply := h.put("/api/v1/transfer-schedule", `{"enabled":true,"timezone":"Invalid/Zone","hours":[]}`); reply.status != 400 || !strings.Contains(string(reply.body), "time zone") {
		t.Fatalf("bad timezone: %d %s", reply.status, reply.body)
	}
}

func waitScheduledRow(t *testing.T, h *harness, hash string, expected func(engine.Torrent) bool) {
	t.Helper()
	h.waitFor(func(s engine.Snapshot) bool {
		for _, row := range s.Rows {
			if row.Hash == hash && expected(row) {
				return true
			}
		}
		return false
	})
}

func TestTransferScheduleClockAcrossDaylightSaving(t *testing.T) {
	hours := make([]string, 168)
	for i := range hours {
		hours[i] = "normal"
	}
	hours[6*24+2], hours[6*24+3] = "pause", "seed"
	schedule, err := engine.NewTransferSchedule(protocol.TransferSchedule{
		Enabled: true, Timezone: "America/Chicago", Hours: hours,
	})
	if err != nil {
		t.Fatal(err)
	}
	before := time.Date(2026, time.March, 8, 7, 30, 0, 0, time.UTC)
	at, next := schedule.Next(before)
	if next != engine.ScheduleSeed || !at.Equal(time.Date(2026, time.March, 8, 8, 0, 0, 0, time.UTC)) {
		t.Fatalf("local 02:00 does not exist: %v %q", at, next)
	}
}

func TestNamedTransferRateProfilesRestoreNormalCaps(t *testing.T) {
	h := newHarness(t, 1, nil)
	h.patch("/api/v1/settings", `{"values":{"throttle.global_down.max_rate":2000,"throttle.global_up.max_rate":500}}`)
	schedule := protocol.TransferSchedule{
		Enabled: true, Timezone: "UTC", Hours: make([]string, 168),
		Profiles: []protocol.TransferRateProfile{
			{Name: "Work calls", DownKiB: 120, UpKiB: 80},
			{Name: "Overnight", DownKiB: 1000, UpKiB: 0},
		},
	}
	apply := func(mode string, want limits) {
		t.Helper()
		for i := range schedule.Hours {
			schedule.Hours[i] = mode
		}
		body, _ := json.Marshal(schedule)
		if got := h.put("/api/v1/transfer-schedule", string(body)); got.status != 200 {
			t.Fatalf("%d %s", got.status, got.body)
		}
		if caps := h.daemonLimits(); caps != want {
			t.Fatalf("%s caps = %+v, want %+v", mode, caps, want)
		}
	}
	apply("limit1", limits{120, 80})
	apply("limit2", limits{1000, 0})
	apply("seed", limits{1000, 0})
	apply("legacy", limits{2000, 500})
	apply("limit1", limits{120, 80})
	apply("normal", limits{2000, 500})
}

func TestStockRtorrentReopensThroughTheDownloadQueue(t *testing.T) {
	h := newManagedHarness(t)
	if got := h.patch("/api/v1/settings", `{"values":{"rstorrent.queue.enabled":true,"rstorrent.queue.max_downloads":1}}`); got.status != 200 {
		t.Fatalf("enable queue: %s", got.body)
	}
	h.waitFor(func(s engine.Snapshot) bool { return s.Queue.Enforcing })
	schedule := protocol.TransferSchedule{Enabled: true, Timezone: "UTC", Hours: make([]string, 168)}
	apply := func(mode string) {
		t.Helper()
		for i := range schedule.Hours {
			schedule.Hours[i] = mode
		}
		body, _ := json.Marshal(schedule)
		if got := h.put("/api/v1/transfer-schedule", string(body)); got.status != 200 {
			t.Fatalf("save %s: %s", mode, got.body)
		}
	}

	apply("pause")
	hh := make([]string, 0, 2)
	for _, name := range []string{"schedule-first", "schedule-second"} {
		data, hash := realTorrent(name, []byte(name))
		hh = append(hh, hash)
		got := addResult(t, h.upload(`{}`, map[string][]byte{name + ".torrent": data}))
		if len(got.Accepted) != 1 || h.waitTorrent(hash).Flags.Has(engine.Started) {
			t.Fatalf("torrent started inside Pause all: %+v", got)
		}
	}
	apply("normal")
	h.waitFor(func(s engine.Snapshot) bool {
		active, queued := 0, 0
		for _, row := range s.Rows {
			if row.Hash != hh[0] && row.Hash != hh[1] {
				continue
			}
			if row.Flags.Has(engine.Started) {
				active++
			}
			if row.Flags.Has(engine.Queued) {
				queued++
			}
		}
		return active == 1 && queued == 1
	})
}
