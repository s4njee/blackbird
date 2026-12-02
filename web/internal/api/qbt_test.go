package api

import (
	"encoding/json"
	"io"
	"net/http"
	"net/http/cookiejar"
	"net/url"
	"strings"
	"testing"

	"blackbird/web/internal/config"
	"blackbird/web/internal/engine"
)

// qbtClient signs in like Sonarr does and keeps the SID cookie.
type qbtClient struct {
	t    *testing.T
	base string
	http *http.Client
}

func newQbtClient(t *testing.T, h *harness) *qbtClient {
	jar, _ := cookiejar.New(nil)
	c := &qbtClient{t: t, base: h.http.URL + "/api/v2/", http: &http.Client{Jar: jar}}
	if status, body := c.post("auth/login", url.Values{"username": {"admin"}, "password": {"correct horse"}}); status != 200 || body != "Ok." {
		t.Fatalf("login = %d %q", status, body)
	}
	return c
}

func (c *qbtClient) post(path string, form url.Values) (int, string) {
	c.t.Helper()
	response, err := c.http.PostForm(c.base+path, form)
	if err != nil {
		c.t.Fatal(err)
	}
	defer response.Body.Close()
	body, _ := io.ReadAll(response.Body)
	return response.StatusCode, string(body)
}

func (c *qbtClient) get(path string, into any) int {
	c.t.Helper()
	response, err := c.http.Get(c.base + path)
	if err != nil {
		c.t.Fatal(err)
	}
	defer response.Body.Close()
	body, _ := io.ReadAll(response.Body)
	if into != nil && response.StatusCode == 200 {
		if err := json.Unmarshal(body, into); err != nil {
			c.t.Fatalf("%s: %v %s", path, err, body)
		}
	}
	return response.StatusCode
}

func TestQbittorrentAPISignIn(t *testing.T) {
	off := newHarness(t, 1, nil)
	if r := off.get("/api/v2/app/webapiVersion"); r.status != http.StatusNotFound {
		t.Fatalf("off by default: %d", r.status)
	}
	h := newHarness(t, 1, func(c *config.Config) { c.QBittorrent.Enabled = true })
	if r := h.do(http.MethodGet, "/api/v2/torrents/info", nil, func(r *http.Request) { r.Header.Del("Cookie") }); r.status != http.StatusForbidden {
		t.Fatalf("without a session: %d", r.status)
	}
	jar, _ := cookiejar.New(nil)
	client := &http.Client{Jar: jar}
	response, _ := client.PostForm(h.http.URL+"/api/v2/auth/login", url.Values{"username": {"admin"}, "password": {"wrong"}})
	body, _ := io.ReadAll(response.Body)
	response.Body.Close()
	if response.StatusCode != 200 || string(body) != "Fails." {
		t.Fatalf("wrong password = %d %q", response.StatusCode, body)
	}
	c := newQbtClient(t, h)
	var version string
	r, _ := c.http.Get(c.base + "app/webapiVersion")
	b, _ := io.ReadAll(r.Body)
	version = string(b)
	if version != "2.11.2" {
		t.Fatalf("version %q", version)
	}
	// Mutations from a foreign web page are refused.
	request, _ := http.NewRequest(http.MethodPost, c.base+"torrents/pause", strings.NewReader("hashes=all"))
	request.Header.Set("Content-Type", "application/x-www-form-urlencoded")
	request.Header.Set("Origin", "https://evil.example")
	response, _ = c.http.Do(request)
	if response.StatusCode != http.StatusForbidden {
		t.Fatalf("cross-origin mutation = %d", response.StatusCode)
	}
}

func TestQbittorrentAPICommands(t *testing.T) {
	h := newHarness(t, 30, func(c *config.Config) { c.QBittorrent.Enabled = true })
	c := newQbtClient(t, h)
	var row engine.Torrent
	for _, r := range h.rows() {
		if r.Flags.Has(engine.HasStatic) && r.Files > 1 && r.Message == "" && r.Status != engine.Errored {
			row = r
			break
		}
	}
	hash := strings.ToLower(row.Hash)

	var info []map[string]any
	if c.get("torrents/info?hashes="+hash, &info); len(info) != 1 || info[0]["hash"] != hash || info[0]["name"] != row.Name {
		t.Fatalf("info %v", info)
	}
	var props map[string]any
	if status := c.get("torrents/properties?hash="+hash, &props); status != 200 || props["save_path"] == "" {
		t.Fatalf("properties %d %v", status, props)
	}
	if status := c.get("torrents/properties?hash="+strings.Repeat("0", 40), nil); status != http.StatusNotFound {
		t.Fatalf("unknown hash = %d", status)
	}
	var files []map[string]any
	if c.get("torrents/files?hash="+hash, &files); len(files) != int(row.Files) || !strings.HasPrefix(files[0]["name"].(string), row.Name+"/") {
		t.Fatalf("files %v", files)
	}
	var trackers []map[string]any
	if status := c.get("torrents/trackers?hash="+hash, &trackers); status != 200 || len(trackers) == 0 {
		t.Fatalf("trackers %d %v", status, trackers)
	}

	// Categories are labels; tags are tags.
	if status, body := c.post("torrents/createCategory", url.Values{"category": {"tv-sonarr"}, "savePath": {"/downloads/tv"}}); status != 200 {
		t.Fatalf("createCategory %d %s", status, body)
	}
	c.post("torrents/setCategory", url.Values{"hashes": {hash}, "category": {"tv-sonarr"}})
	c.post("torrents/addTags", url.Values{"hashes": {hash}, "tags": {"sonarr, hd"}})
	h.waitFor(func(s engine.Snapshot) bool {
		t, _ := h.server.source.Torrent(row.Hash)
		return t.Label == "tv-sonarr" && t.Tags == "hd,sonarr"
	})
	var categories map[string]map[string]any
	if c.get("torrents/categories", &categories); categories["tv-sonarr"]["savePath"] != "/downloads/tv" {
		t.Fatalf("categories %v", categories)
	}
	if c.get("torrents/info?category=tv-sonarr&tag=hd", &info); len(info) != 1 || info[0]["tags"] != "hd, sonarr" {
		t.Fatalf("filtered %v", info)
	}

	// Share limits: -2 inherits, -1 means none.
	c.post("torrents/setShareLimits", url.Values{"hashes": {hash}, "ratioLimit": {"2.5"}, "seedingTimeLimit": {"-1"}, "inactiveSeedingTimeLimit": {"-2"}})
	h.waitFor(func(s engine.Snapshot) bool {
		t, _ := h.server.source.Torrent(row.Hash)
		return t.Limits == `{"ratio":2.5,"seedingMinutes":-1}`
	})
	if c.get("torrents/info?hashes="+hash, &info); info[0]["ratio_limit"] != 2.5 || info[0]["seeding_time_limit"] != float64(-1) || info[0]["inactive_seeding_time_limit"] != float64(-2) {
		t.Fatalf("limits %v %v %v", info[0]["ratio_limit"], info[0]["seeding_time_limit"], info[0]["inactive_seeding_time_limit"])
	}

	// File priorities and a move outside the roots (refused, with a reason).
	if status, body := c.post("torrents/filePrio", url.Values{"hash": {hash}, "id": {"0|1"}, "priority": {"0"}}); status != 200 {
		t.Fatalf("filePrio %d %s", status, body)
	}
	if c.get("torrents/files?hash="+hash, &files); files[0]["priority"] != float64(0) || files[1]["priority"] != float64(0) {
		t.Fatalf("priorities %v", files[:2])
	}
	if status, body := c.post("torrents/setLocation", url.Values{"hashes": {hash}, "location": {"/elsewhere"}}); status < 400 || !strings.Contains(body, "download_roots") {
		t.Fatalf("setLocation without roots = %d %s", status, body)
	}

	// Stop, start, force start.
	c.post("torrents/stop", url.Values{"hashes": {hash}})
	h.waitFor(func(s engine.Snapshot) bool {
		t, _ := h.server.source.Torrent(row.Hash)
		return !t.Flags.Has(engine.Started)
	})
	if c.get("torrents/info?filter=stopped&hashes="+hash, &info); len(info) != 1 || !strings.HasPrefix(info[0]["state"].(string), "stopped") {
		t.Fatalf("stopped %v", info)
	}
	c.post("torrents/setForceStart", url.Values{"hashes": {hash}, "value": {"true"}})
	h.waitFor(func(s engine.Snapshot) bool {
		t, _ := h.server.source.Torrent(row.Hash)
		return t.Flags.Has(engine.Forced)
	})

	// Delete with files when the server can't see them: removed anyway, with a warning.
	if status, body := c.post("torrents/delete", url.Values{"hashes": {hash}, "deleteFiles": {"true"}}); status != 200 || body != "Ok." {
		t.Fatalf("delete %d %s", status, body)
	}
	h.waitFor(func(s engine.Snapshot) bool { _, ok := h.server.source.Torrent(row.Hash); return !ok })
	if !strings.Contains(h.logs.String(), "api=qbittorrent") {
		t.Fatal("commands must be audited")
	}
	found := false
	for _, e := range h.server.daemon.engine.Events("") {
		found = found || e.Hash == row.Hash && strings.Contains(e.Message, "its data wasn't deleted")
	}
	if !found {
		t.Fatal("the delete should warn that the data stayed")
	}
	if status, _ := c.post("torrents/bogusEndpoint", url.Values{}); status != http.StatusNotFound {
		t.Fatalf("unknown endpoint = %d", status)
	}
}
