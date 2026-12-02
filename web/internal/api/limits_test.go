package api

import (
	"context"
	"fmt"
	"net/http"
	"strings"
	"testing"
	"time"

	"blackbird/web/internal/engine"
	"blackbird/web/protocol"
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

func TestEffectiveLimitsListAndPreview(t *testing.T) {
	h := newHarness(t, 60, nil)
	row := h.waitFor(func(s engine.Snapshot) bool {
		for _, r := range s.Rows {
			if r.Flags.Has(engine.HasStatic) && r.Label != "" {
				return true
			}
		}
		return false
	}).Rows[0]
	for _, r := range h.rows() {
		if r.Flags.Has(engine.HasStatic) && r.Label != "" {
			row = r
			break
		}
	}
	if r := h.put("/api/v1/share-limits", fmt.Sprintf(`{"global":{"seedingMinutes":600},"labels":{%q:{"ratio":3}},"minimumSeedingMinutes":30}`, row.Label)); r.status != 200 {
		t.Fatalf("put = %d %s", r.status, r.body)
	}
	h.post("/api/v1/torrents/actions", fmt.Sprintf(`{"hashes":[%q],"action":"set_limits","limits":{"inactiveMinutes":-1}}`, row.Hash))
	h.waitFor(func(s engine.Snapshot) bool {
		for _, r := range s.Rows {
			if r.Hash == row.Hash {
				return r.Limits != ""
			}
		}
		return false
	})

	reply := h.get("/api/v1/torrents/" + strings.ToLower(row.Hash) + "/share-limits")
	conforms(t, "TorrentShareLimits", reply.body)
	var got protocol.TorrentShareLimits
	reply.decode(t, &got)
	e := got.Effective
	if *got.Own.InactiveMinutes != -1 || e.Ratio == nil || *e.Ratio != (protocol.EffectiveLimit{Value: 3, From: "label"}) ||
		*e.SeedingMinutes != (protocol.EffectiveLimit{Value: 600, From: "global"}) || *e.InactiveMinutes != (protocol.EffectiveLimit{Value: -1, From: "torrent"}) ||
		e.Action != (protocol.EffectiveAction{Value: "stop", From: "global"}) || e.MinimumSeedingMinutes != 30 {
		t.Fatalf("effective %+v", got)
	}
	// The General tab carries the same.
	general := h.get("/api/v1/torrents/" + row.Hash + "/general")
	conforms(t, "General", general.body)
	if !strings.Contains(string(general.body), `"shareLimits":{"ratio":{"value":3,"from":"label"}`) {
		t.Fatalf("general %s", general.body)
	}

	var list protocol.TorrentLimitList
	reply = h.get("/api/v1/share-limits/torrents")
	conforms(t, "TorrentLimitList", reply.body)
	reply.decode(t, &list)
	if len(list.Torrents) != 1 || *list.Torrents[row.Hash].InactiveMinutes != -1 {
		t.Fatalf("list %+v", list)
	}

	// The saved settings stop nothing yet; a one-minute seeding limit would stop every seeding torrent.
	var preview protocol.AutomationPreview
	h.get("/api/v1/automation/preview").decode(t, &preview)
	saved := len(preview.Actions)
	reply = h.post("/api/v1/share-limits/preview", `{"global":{"seedingMinutes":1},"labels":{},"minimumSeedingMinutes":0}`)
	if reply.status != 200 {
		t.Fatalf("preview = %d %s", reply.status, reply.body)
	}
	conforms(t, "AutomationPreview", reply.body)
	reply.decode(t, &preview)
	seeding := 0
	for _, r := range h.rows() {
		if r.Flags.Has(engine.Started) && r.Flags.Has(engine.HasStatic) && r.Size > 0 && r.Completed >= r.Size {
			seeding++
		}
	}
	if seeding == 0 || len(preview.Actions) < seeding-1 || !strings.Contains(preview.Actions[0].Reason, "(global); stopped.") {
		t.Fatalf("preview of %d seeding: %d actions (saved settings: %d) %+v", seeding, len(preview.Actions), saved, preview.Actions[:min(2, len(preview.Actions))])
	}
	if r := h.post("/api/v1/share-limits/preview", `{"global":{"seedingMinutes":0},"labels":{},"minimumSeedingMinutes":0}`); r.status != 400 {
		t.Fatalf("bad preview = %d", r.status)
	}
	// Nothing was saved or run.
	var settings protocol.ShareLimitSettings
	h.get("/api/v1/share-limits").decode(t, &settings)
	if *settings.Global.SeedingMinutes != 600 {
		t.Fatalf("settings changed: %+v", settings.Global)
	}
}
