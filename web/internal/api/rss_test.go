package api

import (
	"encoding/json"
	"fmt"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync/atomic"
	"testing"

	"blackbird/web/internal/config"
	"blackbird/web/internal/engine"
	"blackbird/web/protocol"
)

func TestRSSPreviewBaselineQueuedDownloadAndPersistentDeduplication(t *testing.T) {
	h := newHarness(t, 0, func(cfg *config.Config) { cfg.Fetch.AllowPrivate = true })
	torrent, hash := realTorrent("episode-tv-show", []byte("torrent contents"))
	var version atomic.Int32
	var attachmentRequests atomic.Int32
	source := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path == "/file.torrent" {
			attachmentRequests.Add(1)
			w.Write(torrent)
			return
		}
		items := `<item><title>TV Show 1080p old</title><guid>old</guid><enclosure url="/file.torrent" type="application/x-bittorrent"/></item>`
		if version.Load() > 0 {
			items = `<item><title>TV Show 1080p second release</title><guid>same-hash</guid><enclosure url="/file.torrent"/></item>
			       <item><title>TV Show 1080p sample</title><guid>sample</guid><enclosure url="/never-fetch"/></item>
			       <item><title>TV Show 1080p new episode</title><guid>new</guid><enclosure url="/file.torrent"/></item>` + items
		}
		fmt.Fprint(w, "<rss><channel>"+items+"</channel></rss>")
	}))
	defer source.Close()

	// Fill the single download slot, so the RSS match must be queued.
	if got := h.patch("/api/v1/settings", `{"values":{"rstorrent.queue.enabled":true,"rstorrent.queue.max_downloads":1}}`); got.status != 200 {
		t.Fatal(string(got.body))
	}
	h.waitFor(func(s engine.Snapshot) bool { return s.Queue.Enforcing })
	occupier, occupiedHash := realTorrent("occupy-rss-download", []byte("still downloading"))
	if got := addResult(t, h.upload(`{}`, map[string][]byte{"occupied.torrent": occupier})); len(got.Accepted) != 1 {
		t.Fatalf("occupy slot: %+v", got)
	}
	h.waitFor(func(snapshot engine.Snapshot) bool {
		for _, r := range snapshot.Rows {
			if r.Hash == occupiedHash && r.Flags.Has(engine.Started) {
				return true
			}
		}
		return false
	})
	feed := protocol.RSSFeed{Name: "TV torrent feed", URL: source.URL + "/?passkey=do-not-log", Enabled: true, IntervalMinutes: 5,
		Rules: []protocol.RSSRule{{Name: "HD episodes", Enabled: true, Match: "words", Include: "TV Show 1080p", Exclude: "sample", Label: "Television", Destination: "/downloads/TV", Tags: []string{"rss"}, Start: true}}}
	encode := func(v any) string {
		raw, err := json.Marshal(v)
		if err != nil {
			t.Fatal(err)
		}
		return string(raw)
	}
	reply := h.post("/api/v1/rss/preview", encode(feed))
	if reply.status != 200 {
		t.Fatalf("preview: %d %s", reply.status, reply.body)
	}
	if reply.header.Get("Cache-Control") != "no-store" {
		t.Fatal("private feed preview could be cached")
	}
	conforms(t, "RSSPreview", reply.body)
	var preview protocol.RSSPreview
	reply.decode(t, &preview)
	if len(preview.Items) != 1 || preview.Items[0].Rule != "HD episodes" || attachmentRequests.Load() != 0 {
		t.Fatalf("preview %+v, attachment requests %d", preview, attachmentRequests.Load())
	}
	var view protocol.RSSView
	h.get("/api/v1/rss").decode(t, &view)
	if len(view.Feeds) != 0 {
		t.Fatal("preview saved a subscription")
	}
	saved := h.put("/api/v1/rss", encode(protocol.RSSSettings{Feeds: []protocol.RSSFeed{feed}}))
	if saved.status != 200 {
		t.Fatalf("save: %d %s", saved.status, saved.body)
	}
	if saved.header.Get("Cache-Control") != "no-store" {
		t.Fatal("private feed settings could be cached")
	}
	conforms(t, "RSSView", saved.body)
	saved.decode(t, &view)
	feed = view.Feeds[0]
	h.server.pollRSS(t.Context(), feed)
	if attachmentRequests.Load() != 0 {
		t.Fatal("first check downloaded back catalog")
	}
	version.Store(1)
	h.server.pollRSS(t.Context(), feed)
	row := h.waitTorrent(hash)
	if row.Label != "Television" || row.Directory != "/downloads/TV" || row.Tags != "rss" || row.Flags.Has(engine.Started) || !row.Flags.Has(engine.Queued) {
		t.Fatalf("RSS did not apply routing or use queue: %+v", row)
	}
	h.get("/api/v1/rss").decode(t, &view)
	if len(view.History) != 2 || view.History[0].Status != "duplicate" || view.History[1].Status != "added" {
		t.Fatalf("history %+v", view.History)
	}
	requests := attachmentRequests.Load()
	reopened, err := New(h.server.cfg, discard(), Options{})
	if err != nil {
		t.Fatal(err)
	}
	reopened.pollRSS(t.Context(), feed)
	if attachmentRequests.Load() != requests {
		t.Fatal("restart processed the same entries again")
	}
	if strings.Contains(h.logs.String(), "do-not-log") {
		t.Fatal("feed URL credentials appeared in console logs")
	}
}

func TestRSSRejectsPrivateURLsAndInvalidRegexByDefault(t *testing.T) {
	h := newHarness(t, 0, nil)
	if r := h.post("/api/v1/rss/preview", `{"name":"test","url":"http://127.0.0.1:9/feed","rules":[]}`); r.status != 502 || !strings.Contains(string(r.body), "Private-network") {
		t.Fatalf("private feed not blocked: %d %s", r.status, r.body)
	}
	bad := h.put("/api/v1/rss", `{"feeds":[{"name":"test","url":"https://feed.example/rss","rules":[{"name":"bad","enabled":true,"match":"regex","include":"("}]}]}`)
	if bad.status != 400 || !strings.Contains(string(bad.body), "invalid regular expression") {
		t.Fatalf("invalid regex: %d %s", bad.status, bad.body)
	}
}
