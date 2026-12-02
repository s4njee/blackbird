package api

import (
	"context"
	"fmt"
	"net/http"
	"strings"
	"testing"
	"time"

	"rstorrent/web/internal/engine"
	"rstorrent/web/protocol"
)

func (h *harness) put(path, body string) response {
	h.t.Helper()
	return h.do(http.MethodPut, path, strings.NewReader(body), nil)
}

func TestShareLimitSettings(t *testing.T) {
	h := newHarness(t, 2, nil)
	var got protocol.ShareLimitSettings
	h.get("/api/v1/share-limits").decode(t, &got)
	if got.Global.Ratio == nil || *got.Global.Ratio != -1 || len(got.Labels) != 0 {
		t.Fatalf("initial %+v", got)
	}
	for body, want := range map[string]string{
		`{"global":{"ratio":2},"labels":{},"minimumSeedingMinutes":0}`:              "Settings › Queue",
		`{"global":{"seedingMinutes":0},"labels":{},"minimumSeedingMinutes":0}`:     "seedingMinutes",
		`{"global":{},"labels":{"tv":{"action":"burn"}},"minimumSeedingMinutes":0}`: "stop, remove or remove_data",
		`{"global":{},"labels":{" ":{"ratio":1}},"minimumSeedingMinutes":0}`:        "label name",
		`{"global":{},"labels":{},"minimumSeedingMinutes":-5}`:                      "minimumSeedingMinutes",
	} {
		if r := h.put("/api/v1/share-limits", body); r.status != 400 || !strings.Contains(string(r.body), want) {
			t.Errorf("%s: %d %s", body, r.status, r.body)
		}
	}
	reply := h.put("/api/v1/share-limits", `{"global":{"inactiveMinutes":120,"action":"remove"},"labels":{"tv":{"ratio":1.5},"empty":{}},"minimumSeedingMinutes":4320}`)
	if reply.status != 200 {
		t.Fatalf("put = %d %s", reply.status, reply.body)
	}
	reply.decode(t, &got)
	if *got.Global.InactiveMinutes != 120 || *got.Global.Action != "remove" || len(got.Labels) != 1 || *got.Labels["tv"].Ratio != 1.5 || got.MinimumSeedingMinutes != 4320 {
		t.Fatalf("saved %+v", got)
	}
	// The global ratio follows rtorrent's ratio group.
	h.patch("/api/v1/settings", `{"values":{"rstorrent.ratio.enabled":true,"group2.seeding.ratio.min":250}}`)
	h.get("/api/v1/share-limits").decode(t, &got)
	if *got.Global.Ratio != 2.5 {
		t.Fatalf("global ratio %v", *got.Global.Ratio)
	}
	h.patch("/api/v1/settings", `{"values":{"rstorrent.ratio.enabled":false}}`)
}

func TestTorrentLimitsAreStoredAndEnforced(t *testing.T) {
	h := newHarness(t, 200, nil)
	seeding := func(r engine.Torrent) bool {
		return r.Flags.Has(engine.Started) && r.Flags.Has(engine.HasStatic) && r.Size > 0 && r.Completed >= r.Size && r.UpTotal > r.Completed/10
	}
	snapshot := h.waitFor(func(s engine.Snapshot) bool {
		for _, r := range s.Rows {
			if seeding(r) {
				return true
			}
		}
		return false
	})
	var row engine.Torrent
	for _, r := range snapshot.Rows {
		if seeding(r) {
			row = r
			break
		}
	}
	action := func(body string) response {
		t.Helper()
		reply := h.post("/api/v1/torrents/actions", fmt.Sprintf(`{"hashes":[%q],"action":"set_limits",%s}`, row.Hash, body))
		if reply.status != 200 {
			t.Fatalf("set_limits %s = %d %s", body, reply.status, reply.body)
		}
		return reply
	}
	if r := h.post("/api/v1/torrents/actions", fmt.Sprintf(`{"hashes":[%q],"action":"set_limits","limits":{"ratio":0}}`, row.Hash)); r.status != 400 {
		t.Fatalf("bad ratio = %d", r.status)
	}
	if r := h.post("/api/v1/torrents/actions", fmt.Sprintf(`{"hashes":[%q],"action":"stop","limits":{"ratio":1}}`, row.Hash)); r.status != 400 {
		t.Fatalf("limits on stop = %d", r.status)
	}

	// Stored in d.custom and read back by the engine.
	action(`"limits":{"seedingMinutes":5256000}`)
	h.waitFor(func(s engine.Snapshot) bool {
		for _, r := range s.Rows {
			if r.Hash == row.Hash {
				return r.Limits == `{"seedingMinutes":5256000}`
			}
		}
		return false
	})
	// Cleared with null.
	action(`"limits":null`)
	client, err := h.server.daemon.Client(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	if v, err := client.Call(context.Background(), "d.custom", row.Hash, "rstorrent.limits"); err != nil || v != "" {
		t.Fatalf("after clearing: %v %v", v, err)
	}

	// A ratio limit it has already passed stops it on the next evaluation, once.
	action(`"limits":{"ratio":0.05}`)
	h.waitFor(func(s engine.Snapshot) bool {
		for _, r := range s.Rows {
			if r.Hash == row.Hash {
				return r.Limits != ""
			}
		}
		return false
	})
	outcomes := h.server.automation.Tick(context.Background())
	ran := 0
	for _, o := range outcomes {
		if o.Err != nil {
			t.Fatalf("%s: %v", o.Key, o.Err)
		}
		if o.Ran && o.Rule == "share-limits" && o.Hashes[0] == row.Hash {
			ran++
		}
	}
	if ran != 1 {
		t.Fatalf("outcomes %+v", outcomes)
	}
	deadline := time.Now().Add(5 * time.Second)
	for {
		if state, _ := client.Call(context.Background(), "d.state", row.Hash); state == int64(0) {
			break
		}
		if time.Now().After(deadline) {
			t.Fatal("still started")
		}
		time.Sleep(50 * time.Millisecond)
	}
	if !strings.Contains(h.logs.String(), "Share limit reached") {
		t.Fatal("no log line for the share limit")
	}
	found := false
	for _, e := range h.server.daemon.engine.Events(row.Hash) {
		found = found || e.UserID == "automation" && strings.Contains(e.Message, "Share limit reached: ratio")
	}
	if !found {
		t.Fatal("no event for the torrent")
	}
}
