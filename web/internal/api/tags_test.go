package api

import (
	"fmt"
	"strings"
	"testing"

	"blackbird/web/internal/engine"
	"blackbird/web/protocol"
)

func TestTagsThroughTheAPI(t *testing.T) {
	h := newHarness(t, 6, nil)
	rows := h.rows()
	a, b := rows[0].Hash, rows[1].Hash
	tagsOf := func(hash string) string {
		for _, row := range h.rows() {
			if row.Hash == hash {
				return row.Tags
			}
		}
		return "?"
	}
	waitTags := func(hash, want string) {
		t.Helper()
		h.waitFor(func(s engine.Snapshot) bool {
			for _, row := range s.Rows {
				if row.Hash == hash {
					return row.Tags == want
				}
			}
			return false
		})
	}
	act := func(body string, status int) {
		t.Helper()
		if r := h.post("/api/v1/torrents/actions", body); r.status != status {
			t.Fatalf("%s = %d %s", body, r.status, r.body)
		}
	}

	act(fmt.Sprintf(`{"action":"add_tags","hashes":[%q,%q],"tags":["linux","iso","linux"]}`, a, b), 200)
	waitTags(a, "iso,linux")
	waitTags(b, "iso,linux")
	act(fmt.Sprintf(`{"action":"remove_tags","hashes":[%q],"tags":["iso"]}`, a), 200)
	waitTags(a, "linux")

	// Selectors understand tags, exactly and as a search prefix.
	for _, filter := range []protocol.Filter{{Tag: ptr("iso")}, {Search: "tag:IS"}} {
		got, err := resolve(protocol.Targets{Selector: &protocol.Selector{Filter: filter}}, h.rows())
		if err != nil || len(got) != 1 || got[0] != b {
			t.Fatalf("filter %+v matched %v %v", filter, got, err)
		}
	}
	act(`{"action":"set_tags","selector":{"filter":{"tag":"linux"},"except":[]},"tags":["seedbox"]}`, 200)
	waitTags(a, "seedbox")
	waitTags(b, "seedbox")
	act(fmt.Sprintf(`{"action":"set_tags","hashes":[%q],"tags":[]}`, b), 200)
	waitTags(b, "")

	for _, body := range []string{
		fmt.Sprintf(`{"action":"add_tags","hashes":[%q],"tags":["a,b"]}`, a),
		fmt.Sprintf(`{"action":"add_tags","hashes":[%q],"tags":[" padded"]}`, a),
		fmt.Sprintf(`{"action":"add_tags","hashes":[%q]}`, a),
		fmt.Sprintf(`{"action":"remove_tags","hashes":[%q],"tags":[]}`, a),
	} {
		act(body, 400)
	}
	if got := tagsOf(a); got != "seedbox" {
		t.Fatalf("a refused change still changed tags: %q", got)
	}

	// New torrents can be tagged on the way in.
	hash := strings.Repeat("A", 40)
	if r := h.post("/api/v1/torrents", `{"uris":["magnet:?xt=urn:btih:`+hash+`&dn=tagged"],"options":{"start":false,"tags":["new","Fresh"]}}`); r.status != 200 || !strings.Contains(string(r.body), `"accepted":["magnet`) {
		t.Fatalf("add = %d %s", r.status, r.body)
	}
	h.waitFor(func(s engine.Snapshot) bool {
		for _, row := range s.Rows {
			if row.Hash == hash {
				return row.Tags == "Fresh,new"
			}
		}
		return false
	})
	if r := h.post("/api/v1/torrents", `{"uris":["magnet:?xt=urn:btih:`+strings.Repeat("B", 40)+`"],"options":{"tags":["bad,tag"]}}`); r.status != 400 {
		t.Fatalf("bad tag on add = %d %s", r.status, r.body)
	}

	// Tag colours live in preferences.
	if r := h.patch("/api/v1/prefs", `{"tagColors":{"seedbox":"accent"}}`); r.status != 200 {
		t.Fatalf("tag colours = %d %s", r.status, r.body)
	}
	if r := h.patch("/api/v1/prefs", `{"tagColors":{"a,b":"accent"}}`); r.status != 400 {
		t.Fatalf("bad tag colour name = %d %s", r.status, r.body)
	}
}

func ptr[T any](v T) *T { return &v }
