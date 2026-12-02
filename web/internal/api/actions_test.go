package api

import (
	"fmt"
	"net/http"
	"slices"
	"strings"
	"testing"

	"rstorrent/web/internal/engine"
	"rstorrent/web/protocol"
)

func TestActionsTargetsAndFilters(t *testing.T) {
	rows := []engine.Torrent{}
	for i, spec := range []struct {
		name, label, host string
		status            engine.Status
	}{
		{"debian-13.iso", "iso", "debian.org", engine.Downloading},
		{"ubuntu-26.04.iso", "iso", "ubuntu.com", engine.Seeding},
		{"linux-6.14.tar.xz", "kernel", "kernel.org", engine.Paused},
		{"archive.zip", "", "archive.org", engine.Errored},
		{"stalled.iso", "iso", "debian.org", engine.Stalled},
	} {
		row := engine.Torrent{}
		row.Hash, row.Name, row.Label, row.TrackerHost, row.Status = fmt.Sprintf("%040X", i+1), spec.name, spec.label, spec.host, spec.status
		row.Directory = "/mnt/data/" + spec.label
		row.TrackersFailing = spec.status == engine.Errored || spec.status == engine.Stalled
		rows = append(rows, row)
	}
	// Rates and completion for the overlapping groups: 1 downloads, 2 seeds
	// (complete, uploading), 3 is complete but stopped, 4 and 5 are idle.
	rows[0].Size, rows[0].Completed, rows[0].DownRate = 1000, 500, 50
	rows[1].Size, rows[1].Completed, rows[1].UpRate = 1000, 1000, 100
	rows[2].Size, rows[2].Completed = 10, 10
	hash := func(i int) string { return fmt.Sprintf("%040X", i) }
	iso, empty, debian := "iso", "", "debian.org"
	for _, tc := range []struct {
		name    string
		targets protocol.Targets
		want    []int
		err     string
	}{
		{"hashes", protocol.Targets{Hashes: []string{strings.ToLower(hash(2)), hash(1)}}, []int{2, 1}, ""},
		{"duplicate", protocol.Targets{Hashes: []string{hash(1), strings.ToLower(hash(1))}}, nil, "listed twice"},
		{"bad hash", protocol.Targets{Hashes: []string{"xyz"}}, nil, "40-digit"},
		{"both", protocol.Targets{Hashes: []string{hash(1)}, Selector: &protocol.Selector{}}, nil, "not both"},
		{"neither", protocol.Targets{}, nil, "hashes or a selector"},
		{"all", protocol.Targets{Selector: &protocol.Selector{}}, []int{1, 2, 3, 4, 5}, ""},
		{"downloading group", protocol.Targets{Selector: &protocol.Selector{Filter: protocol.Filter{Status: "downloading"}}}, []int{1, 5}, ""},
		{"stopped group", protocol.Targets{Selector: &protocol.Selector{Filter: protocol.Filter{Status: "stopped"}}}, []int{3}, ""},
		{"completed group", protocol.Targets{Selector: &protocol.Selector{Filter: protocol.Filter{Status: "completed"}}}, []int{2, 3}, ""},
		{"active group", protocol.Targets{Selector: &protocol.Selector{Filter: protocol.Filter{Status: "active"}}}, []int{1, 2}, ""},
		{"inactive group", protocol.Targets{Selector: &protocol.Selector{Filter: protocol.Filter{Status: "inactive"}}}, []int{3, 4, 5}, ""},
		{"stalled group", protocol.Targets{Selector: &protocol.Selector{Filter: protocol.Filter{Status: "stalled"}}}, []int{5}, ""},
		{"queued group", protocol.Targets{Selector: &protocol.Selector{Filter: protocol.Filter{Status: "queued"}}}, nil, ""},
		{"label and except", protocol.Targets{Selector: &protocol.Selector{Filter: protocol.Filter{Label: &iso}, Except: []string{hash(2)}}}, []int{1, 5}, ""},
		{"unlabeled", protocol.Targets{Selector: &protocol.Selector{Filter: protocol.Filter{Label: &empty}}}, []int{4}, ""},
		{"tracker", protocol.Targets{Selector: &protocol.Selector{Filter: protocol.Filter{Tracker: &debian}}}, []int{1, 5}, ""},
		{"all trackers failing", protocol.Targets{Selector: &protocol.Selector{Filter: protocol.Filter{Failing: true}}}, []int{4, 5}, ""},
		{"failing and label", protocol.Targets{Selector: &protocol.Selector{Filter: protocol.Filter{Failing: true, Label: &iso}}}, []int{5}, ""},
		{"search terms", protocol.Targets{Selector: &protocol.Selector{Filter: protocol.Filter{Search: "ISO deb"}}}, []int{1}, ""},
		{"search prefixes", protocol.Targets{Selector: &protocol.Selector{Filter: protocol.Filter{Search: "label:kern path:/mnt"}}}, []int{3}, ""},
		{"status prefix", protocol.Targets{Selector: &protocol.Selector{Filter: protocol.Filter{Search: "status:err"}}}, []int{4}, ""},
		{"bad status", protocol.Targets{Selector: &protocol.Selector{Filter: protocol.Filter{Status: "sleeping"}}}, nil, "unknown status"},
	} {
		got, err := resolve(tc.targets, rows)
		if tc.err != "" {
			if err == nil || !strings.Contains(err.Error(), tc.err) {
				t.Errorf("%s: error %v, want %q", tc.name, err, tc.err)
			}
			continue
		}
		var want []string
		for _, i := range tc.want {
			want = append(want, hash(i))
		}
		if tc.targets.Selector != nil {
			slices.Sort(want)
		}
		if err != nil || !slices.Equal(got, want) {
			t.Errorf("%s: got %v %v, want %v", tc.name, got, err, want)
		}
	}
}

func TestActionsAgainstMock(t *testing.T) {
	h := newHarness(t, 12, nil)
	rows := h.rows()
	first, second := rows[0].Hash, rows[1].Hash

	var result protocol.BatchResult
	reply := h.post("/api/v1/torrents/actions", fmt.Sprintf(`{"action":"pause","hashes":["%s","%s"]}`, first, second))
	if reply.status != 200 {
		t.Fatalf("pause = %d %s", reply.status, reply.body)
	}
	reply.decode(t, &result)
	if len(result.OK) != 2 || len(result.Failed) != 0 {
		t.Fatalf("pause result %+v", result)
	}
	h.waitFor(func(s engine.Snapshot) bool {
		for _, row := range s.Rows {
			if (row.Hash == first || row.Hash == second) && !row.Flags.Has(engine.PausedByUs) {
				return false
			}
		}
		return true
	})

	// A selector labels every torrent but one.
	reply = h.post("/api/v1/torrents/actions", fmt.Sprintf(`{"action":"set_label","label":"linux","selector":{"filter":{},"except":["%s"]}}`, first))
	reply.decode(t, &result)
	if reply.status != 200 || len(result.OK) != 11 {
		t.Fatalf("set_label = %d %+v", reply.status, result)
	}
	h.waitFor(func(s engine.Snapshot) bool {
		labelled := 0
		for _, row := range s.Rows {
			if row.Label == "linux" {
				labelled++
			}
		}
		return labelled == 11
	})

	reply = h.post("/api/v1/torrents/actions", fmt.Sprintf(`{"action":"set_priority","priority":3,"hashes":["%s"]}`, first))
	reply.decode(t, &result)
	if reply.status != 200 || len(result.OK) != 1 {
		t.Fatalf("set_priority = %d %s", reply.status, reply.body)
	}

	last := rows[len(rows)-1].Hash
	reply = h.post("/api/v1/torrents/actions", fmt.Sprintf(`{"action":"queue_move","queueMove":"top","hashes":["%s"]}`, last))
	reply.decode(t, &result)
	if reply.status != 200 || len(result.OK) != 1 {
		t.Fatalf("queue_move = %d %s", reply.status, reply.body)
	}
	h.waitFor(func(s engine.Snapshot) bool {
		for _, row := range s.Rows {
			if row.Hash == last {
				return row.QueuePosition == engine.OptionalUint32{Value: 1, Valid: true}
			}
		}
		return false
	})

	missing := strings.Repeat("F", 40)
	reply = h.post("/api/v1/torrents/actions", fmt.Sprintf(`{"action":"start","hashes":["%s","%s"]}`, first, missing))
	reply.decode(t, &result)
	if reply.status != 200 || len(result.OK) != 1 || len(result.Failed) != 1 || result.Failed[0].Hash != missing {
		t.Fatalf("partial failure = %d %s", reply.status, reply.body)
	}

	for body, want := range map[string]string{
		`{"action":"set_label","hashes":["` + first + `"]}`:                                  "needs label",
		`{"action":"start","label":"x","hashes":["` + first + `"]}`:                          "don't belong",
		`{"action":"queue_move","hashes":["` + first + `"]}`:                                 "queueMove or queuePosition",
		`{"action":"queue_move","queuePosition":0,"hashes":["` + first + `"]}`:               "starts at 1",
		`{"action":"set_priority","priority":4,"hashes":["` + first + `"]}`:                  "0–3",
		`{"action":"explode","hashes":["` + first + `"]}`:                                    "unknown action",
		`{"action":"start","hashes":["` + first + `"],"selector":{"filter":{},"except":[]}}`: "not both",
		`{"action":"start","hashes":["` + first + `"],"extra":1}`:                            "unknown field",
	} {
		reply := h.post("/api/v1/torrents/actions", body)
		if reply.status != 400 || !strings.Contains(string(reply.body), want) {
			t.Errorf("%s: %d %s, want %q", body, reply.status, reply.body, want)
		}
	}
	noToken := h.do(http.MethodPost, "/api/v1/torrents/actions", strings.NewReader(`{"action":"start","hashes":["`+first+`"]}`), func(r *http.Request) {
		r.Header.Del("X-CSRF-Token")
	})
	if noToken.status != 403 {
		t.Fatalf("missing CSRF token = %d", noToken.status)
	}
	if logs := h.logs.String(); !strings.Contains(logs, "msg=audit user=admin") || !strings.Contains(logs, "action=set_label count=11") {
		t.Fatalf("audit log missing:\n%s", logs)
	}
}

func TestActionsIdempotency(t *testing.T) {
	h := newHarness(t, 3, nil)
	hash := h.rows()[0].Hash
	body := `{"action":"recheck","hashes":["` + hash + `"]}`
	withKey := func(key string) func(*http.Request) {
		return func(r *http.Request) { r.Header.Set("Idempotency-Key", key) }
	}
	first := h.do(http.MethodPost, "/api/v1/torrents/actions", strings.NewReader(body), withKey("retry-1"))
	second := h.do(http.MethodPost, "/api/v1/torrents/actions", strings.NewReader(body), withKey("retry-1"))
	if first.status != 200 || second.status != 200 || string(first.body) != string(second.body) || second.header.Get("Idempotent-Replayed") != "true" {
		t.Fatalf("replay: %d %s / %d %s %v", first.status, first.body, second.status, second.body, second.header)
	}
	if n := strings.Count(h.logs.String(), "action=recheck"); n != 1 {
		t.Fatalf("the retried action ran %d times", n)
	}
	other := h.do(http.MethodPost, "/api/v1/torrents/actions", strings.NewReader(`{"action":"start","hashes":["`+hash+`"]}`), withKey("retry-1"))
	if other.status != 422 {
		t.Fatalf("reused key with another body = %d", other.status)
	}
	fresh := h.do(http.MethodPost, "/api/v1/torrents/actions", strings.NewReader(body), withKey("retry-2"))
	if fresh.status != 200 || fresh.header.Get("Idempotent-Replayed") != "" || strings.Count(h.logs.String(), "action=recheck") != 2 {
		t.Fatalf("a new key must run again: %d", fresh.status)
	}
}
