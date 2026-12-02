package api

import (
	"context"
	"encoding/json"
	"strings"
	"testing"

	"rstorrent/web/internal/automation"
	"rstorrent/web/internal/engine"
	"rstorrent/web/protocol"
)

// stopOne stops one named torrent, once.
type stopOne struct{ hash string }

func (stopOne) Name() string { return "test-stop" }
func (r stopOne) Evaluate(_ context.Context, in automation.Input) ([]automation.Action, error) {
	for _, row := range in.Snapshot.Rows {
		if row.Hash == r.hash && row.Flags.Has(engine.Started) {
			return []automation.Action{{
				Key: "stop/" + r.hash, Hashes: []string{r.hash},
				Command: &engine.Command{Action: engine.Stop}, Reason: "Stopped by the test rule",
			}}, nil
		}
	}
	return nil, nil
}

func TestAutomationPreviewIsEmptyWithoutRules(t *testing.T) {
	h := newHarness(t, 3, nil)
	reply := h.get("/api/v1/automation/preview")
	if reply.status != 200 {
		t.Fatalf("preview = %d %s", reply.status, reply.body)
	}
	conforms(t, "AutomationPreview", reply.body)
	var preview protocol.AutomationPreview
	reply.decode(t, &preview)
	if len(preview.Actions) != 0 {
		t.Fatalf("actions %+v", preview.Actions)
	}
}

func TestAutomationActsThroughTheCommandPath(t *testing.T) {
	h := newHarness(t, 6, nil)
	var target string
	for _, row := range h.rows() {
		if row.Flags.Has(engine.Started) {
			target = row.Hash
			break
		}
	}
	if target == "" {
		t.Skip("the mock has no started torrent")
	}
	s := h.server
	newRunner := func() *automation.Runner {
		runner, err := automation.New(s.source, automationExecutor{s}, s.daemon.engine.Record, s.state, automation.Config{}, stopOne{target})
		if err != nil {
			t.Fatal(err)
		}
		return runner
	}
	s.automation = newRunner()

	// The dry run lists the action and changes nothing.
	reply := h.get("/api/v1/automation/preview")
	conforms(t, "AutomationPreview", reply.body)
	var preview protocol.AutomationPreview
	reply.decode(t, &preview)
	if len(preview.Actions) != 1 || preview.Actions[0].Rule != "test-stop" || preview.Actions[0].Hashes[0] != target {
		t.Fatalf("preview %+v", preview)
	}

	out := s.automation.Tick(context.Background())
	if len(out) != 1 || !out[0].Ran || out[0].Err != nil {
		t.Fatalf("tick %+v", out)
	}
	h.waitFor(func(snap engine.Snapshot) bool {
		for _, row := range snap.Rows {
			if row.Hash == target {
				return !row.Flags.Has(engine.Started)
			}
		}
		return false
	})
	// Audited as the automation user, and in the torrent's log.
	if !strings.Contains(h.logs.String(), "user=automation") || !strings.Contains(h.logs.String(), "action=stop") {
		t.Fatalf("no audit line:\n%s", h.logs.String())
	}
	found := false
	for _, event := range s.daemon.engine.Events(target) {
		if strings.Contains(event.Message, "Automation (test-stop): Stopped by the test rule") {
			found = true
		}
	}
	if !found {
		t.Fatalf("event log %+v", s.daemon.engine.Events(target))
	}

	// The state file remembers it: a restarted runner doesn't repeat it,
	// even once the torrent runs again.
	data, err := json.Marshal(s.state.data.Automation)
	if err != nil || !strings.Contains(string(data), "stop/"+target) {
		t.Fatalf("state %s %v", data, err)
	}
	if r := h.post("/api/v1/torrents/actions", `{"action":"start","hashes":["`+target+`"]}`); r.status != 200 {
		t.Fatalf("start = %d %s", r.status, r.body)
	}
	h.waitFor(func(snap engine.Snapshot) bool {
		for _, row := range snap.Rows {
			if row.Hash == target {
				return row.Flags.Has(engine.Started)
			}
		}
		return false
	})
	if out := newRunner().Tick(context.Background()); len(out) != 0 {
		t.Fatalf("repeated after restart: %+v", out)
	}
}
