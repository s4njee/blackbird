package api

import (
	"context"
	"fmt"
	"net/http"
	"strings"
	"testing"
	"time"

	"github.com/coder/websocket"

	"rstorrent/web/internal/engine"
	"rstorrent/web/protocol"
)

// whyOf polls the Why? answers until want accepts them.
func (h *harness) whyOf(t *testing.T, hash string, want func([]protocol.WhyAnswer) bool) []protocol.WhyAnswer {
	t.Helper()
	deadline := time.Now().Add(10 * time.Second)
	for {
		reply := h.get("/api/v1/torrents/" + strings.ToLower(hash) + "/why")
		if reply.status != 200 {
			t.Fatalf("why = %d %s", reply.status, reply.body)
		}
		conforms(t, "Why", reply.body)
		var why protocol.Why
		reply.decode(t, &why)
		if why.Hash != hash {
			t.Fatalf("why for %s, asked %s", why.Hash, hash)
		}
		if want(why.Answers) {
			return why.Answers
		}
		if time.Now().After(deadline) {
			t.Fatalf("answers %+v", why.Answers)
		}
		time.Sleep(50 * time.Millisecond)
	}
}

func first(code string) func([]protocol.WhyAnswer) bool {
	return func(answers []protocol.WhyAnswer) bool { return answers[0].Code == code }
}

func TestWhyAnswersFromTheLiveRowAndTheDaemon(t *testing.T) {
	h := newHarness(t, 40, nil)
	snapshot := h.waitFor(func(s engine.Snapshot) bool {
		for _, r := range s.Rows {
			if r.Flags.Has(engine.HasStatic) && r.Files > 0 && r.Flags.Has(engine.Started) && r.Completed < r.Size && r.DownRate == 0 && r.Message == "" {
				return true
			}
		}
		return false
	})
	var row engine.Torrent
	for _, r := range snapshot.Rows {
		if r.Flags.Has(engine.HasStatic) && r.Files > 0 && r.Flags.Has(engine.Started) && r.Completed < r.Size && r.DownRate == 0 && r.Message == "" {
			row = r
			break
		}
	}
	hashes := fmt.Sprintf(`{"hashes":[%q],"action":%%q}`, row.Hash)

	// Stopped: the fix is Start.
	if r := h.post("/api/v1/torrents/actions", fmt.Sprintf(hashes, "stop")); r.status != 200 {
		t.Fatalf("stop = %d %s", r.status, r.body)
	}
	answers := h.whyOf(t, row.Hash, first("stopped"))
	if answers[0].Severity != "blocking" || answers[0].Action != "start" {
		t.Fatalf("stopped %+v", answers[0])
	}

	// Started again: no longer stopped.
	h.post("/api/v1/torrents/actions", fmt.Sprintf(hashes, "start"))
	h.whyOf(t, row.Hash, func(a []protocol.WhyAnswer) bool { return a[0].Code != "stopped" && a[0].Code != "paused" })

	// Every file skipped: read from the daemon, the fix is the Files tab.
	indexes := make([]string, row.Files)
	for i := range indexes {
		indexes[i] = fmt.Sprint(i)
	}
	base := "/api/v1/torrents/" + strings.ToLower(row.Hash)
	if r := h.post(base+"/files/priority", `{"indexes":[`+strings.Join(indexes, ",")+`],"priority":"skip"}`); r.status != 200 {
		t.Fatalf("skip = %d %s", r.status, r.body)
	}
	answers = h.whyOf(t, row.Hash, first("all_skipped"))
	if answers[0].Action != "files" {
		t.Fatalf("all skipped %+v", answers[0])
	}

	if r := h.get("/api/v1/torrents/" + strings.Repeat("0", 40) + "/why"); r.status != 404 {
		t.Fatalf("unknown torrent = %d", r.status)
	}
}

func TestFocusingWhyKeepsTheConnection(t *testing.T) {
	h := newHarness(t, 1, nil)
	hash := h.rows()[0].Hash
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	conn, _, err := websocket.Dial(ctx, "ws"+strings.TrimPrefix(h.http.URL, "http")+"/api/live", &websocket.DialOptions{
		HTTPHeader: http.Header{"Cookie": {h.cookie.String()}, "Origin": {h.http.URL}},
	})
	if err != nil {
		t.Fatal(err)
	}
	defer conn.CloseNow()
	conn.SetReadLimit(64 << 20)
	for _, frame := range []string{fmt.Sprintf(`{"t":"focus","hash":%q,"tab":"why"}`, hash), `{"t":"focus","hash":null,"tab":"bogus"}`} {
		if err := conn.Write(ctx, websocket.MessageText, []byte(frame)); err != nil {
			t.Fatal(err)
		}
	}
	// The bogus tab closes the connection; "why" before it must not have.
	for {
		_, _, err := conn.Read(ctx)
		if err == nil {
			continue
		}
		if !strings.Contains(err.Error(), "unknown detail tab") {
			t.Fatalf("closed for %v", err)
		}
		return
	}
}
