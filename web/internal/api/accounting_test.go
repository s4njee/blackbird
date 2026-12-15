package api

import (
	"encoding/csv"
	"fmt"
	"net/url"
	"strings"
	"testing"
	"time"

	"blackbird/web/internal/accounting"
	"blackbird/web/protocol"
)

func TestActivityReadsStockInventoryPersistsAndExportsHistory(t *testing.T) {
	h := newManagedHarness(t)
	ctx := t.Context()
	start := time.Now()
	if err := h.server.captureActivity(ctx, start); err != nil {
		t.Fatal(err)
	}
	client, err := h.server.daemon.Client(ctx)
	if err != nil {
		t.Fatal(err)
	}
	first, err := client.Call(ctx, accountingInstance)
	if err != nil || first == "" {
		t.Fatalf("the daemon did not accept a volatile accounting identifier: %v, %v", first, err)
	}
	data, hash := realTorrent("activity-existing", []byte("sample"))
	got := addResult(t, h.upload(`{"label":"=Original","start":false}`, map[string][]byte{"activity.torrent": data}))
	if len(got.Accepted) != 1 {
		t.Fatalf("load: %+v", got)
	}
	h.waitTorrent(hash)
	if err := h.server.captureActivity(ctx, start.Add(10*time.Second)); err != nil {
		t.Fatal(err)
	}
	second, err := client.Call(ctx, accountingInstance)
	if err != nil || second != first {
		t.Fatalf("instance unexpectedly changed: %v %v", second, err)
	}
	path := "/api/v1/torrent-history"
	reply := h.get(path + "?label=" + url.QueryEscape("=Original"))
	if reply.status != 200 {
		t.Fatalf("%d %s", reply.status, reply.body)
	}
	conforms(t, "TorrentHistory", reply.body)
	var history protocol.TorrentHistory
	reply.decode(t, &history)
	if history.Total != 1 || len(history.Entries) != 1 || !history.Entries[0].Live || history.Entries[0].Kind != "added" || history.Entries[0].Tracker != "127.0.0.1" {
		t.Fatalf("expected a live history record with the primary tracker: %+v", history)
	}
	if r := h.post("/api/v1/torrents/remove", fmt.Sprintf(`{"hashes":[%q],"withData":false}`, hash)); r.status != 200 {
		t.Fatalf("remove: %d %s", r.status, r.body)
	}
	if err := h.server.captureActivity(ctx, start.Add(20*time.Second)); err != nil {
		t.Fatal(err)
	}
	reply = h.get(path + "?export=csv")
	formatted, err := csv.NewReader(strings.NewReader(string(reply.body))).ReadAll()
	if err != nil || len(formatted) != 3 || formatted[1][1] != "removed" || formatted[1][4] != "'=Original" {
		t.Fatalf("unexpected CSV %q: %v", formatted, err)
	}
	other, err := New(h.cfg, discard(), Options{})
	if err != nil {
		t.Fatal(err)
	}
	if saved := other.accounting.History(accounting.HistoryQuery{Limit: 100}); saved.Total != 2 {
		t.Fatalf("restart lost history: %+v", saved)
	}
}

func TestTrafficReadAPIUsesExactByteCountsAndDateFilters(t *testing.T) {
	h := newHarness(t, 0, nil)
	start := time.Date(2026, 12, 5, 11, 10, 0, 0, time.UTC)
	a, b := accounting.Bytes{Down: 40, Up: 5}, accounting.Bytes{Down: 1588, Up: 90}
	if err := h.server.accounting.Record(accounting.Sample{At: start, Process: "test", Global: &a}); err != nil {
		t.Fatal(err)
	}
	if err := h.server.accounting.Record(accounting.Sample{At: start.Add(time.Minute), Process: "test", Global: &b}); err != nil {
		t.Fatal(err)
	}
	res := h.get("/api/v1/traffic?period=month&from=2026-12&to=2026-12")
	conforms(t, "TrafficReport", res.body)
	var traffic protocol.TrafficReport
	res.decode(t, &traffic)
	if len(traffic.Rows) != 1 || traffic.Rows[0].Downloaded != 1548 || traffic.Rows[0].Uploaded != 85 {
		t.Fatalf("traffic %+v", traffic.Rows)
	}
	if csv := h.get("/api/v1/traffic?period=year&export=csv"); csv.status != 200 || !strings.Contains(string(csv.body), "2026,total,,1548,85") {
		t.Fatalf("exact CSV bytes: %s", csv.body)
	}
	if bad := h.get("/api/v1/traffic?period=month&from=2026-12-05"); bad.status != 400 {
		t.Fatalf("bad date accepted: %d", bad.status)
	}
}
