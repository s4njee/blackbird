package api

import (
	"context"
	"strings"
	"testing"
	"time"

	"blackbird/web/internal/engine"
	"blackbird/web/protocol"
)

// TestSeedingRatioGroup turns on rtorrent's ratio group (E26.2) against the
// mock's simulated upload: torrents seeding past the ratio stop, without the
// server doing anything further.
func TestSeedingRatioGroup(t *testing.T) {
	h := newHarness(t, 200, nil)
	values := h.settings()
	if values["rstorrent.ratio.enabled"] != false || values["group2.seeding.ratio.min"] != float64(200) ||
		values["group2.seeding.ratio.upload"] != float64(20) || values["group2.seeding.ratio.max"] != float64(300) {
		t.Fatalf("defaults %v", values)
	}
	// Seeding torrents over 1.5 before the rule is on.
	snapshot := h.waitFor(func(s engine.Snapshot) bool {
		for _, r := range s.Rows {
			if r.Flags.Has(engine.Started) && r.Size > 0 && r.Completed >= r.Size && r.UpTotal*100 >= r.Completed*150 {
				return true
			}
		}
		return false
	})
	var over []string
	for _, r := range snapshot.Rows {
		if r.Flags.Has(engine.Started) && r.Size > 0 && r.Completed >= r.Size && r.UpTotal*100 >= r.Completed*150 {
			over = append(over, r.Hash)
		}
	}

	reply := h.patch("/api/v1/settings", `{"values":{"rstorrent.ratio.enabled":true,"group2.seeding.ratio.min":150,"group2.seeding.ratio.upload":0,"group2.seeding.ratio.max":0}}`)
	var result protocol.SettingsResult
	reply.decode(t, &result)
	if reply.status != 200 || len(result.Failed) != 0 || result.Values["rstorrent.ratio.enabled"] != true || result.Values["group2.seeding.ratio.min"] != float64(150) {
		t.Fatalf("patch = %d %s", reply.status, reply.body)
	}
	// rtorrent stops them on its own; ask it directly rather than wait for a full poll.
	client, err := h.server.daemon.Client(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	deadline := time.Now().Add(10 * time.Second)
	for _, hash := range over {
		for {
			state, err := client.Call(context.Background(), "d.state", hash)
			ignoring, _ := client.Call(context.Background(), "d.ignore_commands", hash)
			if err == nil && state == int64(0) && ignoring == int64(1) {
				break
			}
			if time.Now().After(deadline) {
				t.Fatalf("%s still seeding: state %v, ignore_commands %v", hash, state, ignoring)
			}
			time.Sleep(100 * time.Millisecond)
		}
	}

	var snippet protocol.RCSnippet
	h.get("/api/v1/settings/rc-snippet").decode(t, &snippet)
	for _, want := range []string{"group2.seeding.ratio.min.set = 150", "group2.seeding.ratio.upload.set = 0", "method.insert = rstorrent.ratio.enabled, value, 1", "group.seeding.ratio.enable ="} {
		if !strings.Contains(snippet.Text, want) {
			t.Errorf("snippet lacks %q:\n%s", want, snippet.Text)
		}
	}

	// Off again: the variable reads back as off, and the snippet leaves the rule out.
	h.patch("/api/v1/settings", `{"values":{"rstorrent.ratio.enabled":false,"group2.seeding.ratio.upload":64}}`)
	values = h.settings()
	if values["rstorrent.ratio.enabled"] != false || values["group2.seeding.ratio.upload"] != float64(64) {
		t.Fatalf("after turning it off %v", values)
	}
	h.get("/api/v1/settings/rc-snippet").decode(t, &snippet)
	if strings.Contains(snippet.Text, "group.seeding.ratio.enable") || !strings.Contains(snippet.Text, "group2.seeding.ratio.upload.set = 67108864") {
		t.Fatalf("snippet with the rule off:\n%s", snippet.Text)
	}
}
