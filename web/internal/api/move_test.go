package api

import (
	"context"
	"strings"
	"testing"

	"rstorrent/web/internal/settings"
	"rstorrent/web/protocol"
)

func TestMoveCompletedIsRtorrentsRule(t *testing.T) {
	h := newHarness(t, 2, nil)
	if v := h.settings()["rstorrent.move_completed"]; v != "" {
		t.Fatalf("initial %v", v)
	}
	reply := h.patch("/api/v1/settings", `{"values":{"rstorrent.move_completed":"/downloads/completed/{label}"}}`)
	var result protocol.SettingsResult
	reply.decode(t, &result)
	if reply.status != 200 || len(result.Failed) != 0 || result.Values["rstorrent.move_completed"] != "/downloads/completed/{label}" {
		t.Fatalf("patch = %d %s", reply.status, reply.body)
	}
	// The rule is in the daemon: its handlers and its template variables.
	client, err := h.server.daemon.Client(context.Background())
	if err != nil {
		t.Fatal(err)
	}
	for _, event := range []string{"event.download.finished", "event.download.hash_done"} {
		if has, err := client.Call(context.Background(), "method.has_key", "", event, settings.MoveHandler); err != nil || has != int64(1) {
			t.Fatalf("%s handler: %v %v", event, has, err)
		}
	}
	if prefix, _ := client.Call(context.Background(), settings.MovePrefixVar, ""); prefix != "/downloads/completed/" {
		t.Fatalf("prefix %v", prefix)
	}
	var snippet protocol.RCSnippet
	h.get("/api/v1/settings/rc-snippet").decode(t, &snippet)
	if !strings.Contains(snippet.Text, settings.MoveRC("/downloads/completed/{label}")) {
		t.Fatalf("snippet:\n%s", snippet.Text)
	}
	for body, want := range map[string]string{
		`{"values":{"rstorrent.move_completed":"relative/{label}"}}`:   "absolute path",
		`{"values":{"rstorrent.move_completed":"/a/{label}/{label}"}}`: "at most once",
	} {
		h.patch("/api/v1/settings", body).decode(t, &result)
		if len(result.Failed) != 1 || !strings.Contains(result.Failed[0].Fault, want) {
			t.Errorf("%s: %+v", body, result.Failed)
		}
	}
	// Cleared: nothing moves, and the snippet leaves the rule out.
	h.patch("/api/v1/settings", `{"values":{"rstorrent.move_completed":""}}`)
	h.get("/api/v1/settings/rc-snippet").decode(t, &snippet)
	if h.settings()["rstorrent.move_completed"] != "" || strings.Contains(snippet.Text, "rstorrent.move.") {
		t.Fatalf("after clearing:\n%s", snippet.Text)
	}
}

func TestMoveRuleCarriesOverTheServersOldValue(t *testing.T) {
	h := newHarness(t, 1, nil)
	h.server.state.mu.Lock()
	h.server.state.data.Values[settings.MoveCompleted] = "/downloads/old/{label}"
	h.server.state.mu.Unlock()
	if v := h.settings()[settings.MoveCompleted]; v != "/downloads/old/{label}" {
		t.Fatalf("before install %v", v)
	}
	h.server.moveTick(context.Background())
	if v := h.settings()[settings.MoveCompleted]; v != "/downloads/old/{label}" {
		t.Fatalf("after install %v", v)
	}
	h.server.state.mu.Lock()
	_, kept := h.server.state.data.Values[settings.MoveCompleted]
	h.server.state.mu.Unlock()
	if kept {
		t.Fatal("the old value should now live in rtorrent only")
	}
}
