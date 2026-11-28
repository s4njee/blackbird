package api

import (
	"context"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"rstorrent/web/internal/auth"
	"rstorrent/web/internal/config"
	"rstorrent/web/internal/engine"
	"rstorrent/web/internal/settings"
	"rstorrent/web/protocol"
)

func (h *harness) settings() map[string]any {
	h.t.Helper()
	reply := h.get("/api/v1/settings")
	if reply.status != 200 {
		h.t.Fatalf("settings = %d %s", reply.status, reply.body)
	}
	conforms(h.t, "Settings", reply.body)
	var s protocol.Settings
	reply.decode(h.t, &s)
	return s.Values
}

func (h *harness) patch(path, body string) response {
	h.t.Helper()
	return h.do(http.MethodPatch, path, strings.NewReader(body), nil)
}

func (h *harness) daemonLimits() limits {
	h.t.Helper()
	l, err := h.server.readLimits(context.Background())
	if err != nil {
		h.t.Fatal(err)
	}
	return l
}

func TestSettingsReadAndWrite(t *testing.T) {
	h := newHarness(t, 2, nil)
	values := h.settings()
	if values["network.port_range"] == nil || values["protocol.encryption"] != nil || values["rstorrent.queue.enabled"] != false {
		t.Fatalf("initial values %v", values)
	}

	reply := h.patch("/api/v1/settings", `{"values":{
		"network.port_range":"6881-6889","protocol.encryption":"require","throttle.global_down.max_rate":1024,
		"protocol.pex":"maybe","no.such.key":1,"throttle.max_peers.normal":0
	}}`)
	if reply.status != 200 {
		t.Fatalf("patch = %d %s", reply.status, reply.body)
	}
	conforms(t, "SettingsResult", reply.body)
	var result protocol.SettingsResult
	reply.decode(t, &result)
	failed := map[string]string{}
	for _, f := range result.Failed {
		failed[f.Key] = f.Fault
	}
	if len(failed) != 3 || !strings.Contains(failed["protocol.pex"], "true or false") || failed["no.such.key"] != "unknown setting" ||
		!strings.Contains(failed["throttle.max_peers.normal"], "1 to 65535") {
		t.Fatalf("failures %v", failed)
	}
	if result.Values["network.port_range"] != "6881-6889" || result.Values["protocol.encryption"] != "require" ||
		result.Values["throttle.global_down.max_rate"] != float64(1024) {
		t.Fatalf("values after patch %v", result.Values)
	}
	if !strings.Contains(h.logs.String(), "action=settings") {
		t.Fatal("settings changes must be audited")
	}

	var snippet protocol.RCSnippet
	h.get("/api/v1/settings/rc-snippet").decode(t, &snippet)
	for _, want := range []string{"network.port_range.set = 6881-6889", "throttle.global_down.max_rate.set_kb = 1024", "protocol.encryption.set = allow_incoming,try_outgoing,enable_retry,require,require_RC4"} {
		if !strings.Contains(snippet.Text, want) {
			t.Errorf("snippet lacks %q:\n%s", want, snippet.Text)
		}
	}

	// Queue settings reach the engine.
	h.patch("/api/v1/settings", `{"values":{"rstorrent.queue.enabled":true,"rstorrent.queue.max_downloads":3}}`)
	if q := h.server.daemon.engine.QueueState().Config; !q.Enabled || q.MaxDownloads != 3 {
		t.Fatalf("queue config %+v", q)
	}
}

func TestAltLimitsAndSchedule(t *testing.T) {
	stateFile := filepath.Join(t.TempDir(), "state.json")
	h := newHarness(t, 1, func(c *config.Config) { c.StateFile = stateFile })
	h.patch("/api/v1/settings", `{"values":{"throttle.global_down.max_rate":2000,"throttle.global_up.max_rate":500,"rstorrent.alt.down":100,"rstorrent.alt.up":50}}`)
	if l := h.daemonLimits(); l != (limits{2000, 500}) {
		t.Fatalf("normal limits %+v", l)
	}
	h.patch("/api/v1/settings", `{"values":{"rstorrent.alt.enabled":true}}`)
	if l := h.daemonLimits(); l != (limits{100, 50}) {
		t.Fatalf("alternative limits not applied: %+v", l)
	}
	values := h.settings()
	if values["throttle.global_down.max_rate"] != float64(2000) || values["rstorrent.alt.enabled"] != true {
		t.Fatalf("while on, the limit keys show the normal limits: %v", values)
	}
	// Editing the normal limit while alternative limits are on changes what is restored.
	h.patch("/api/v1/settings", `{"values":{"throttle.global_down.max_rate":3000}}`)
	if l := h.daemonLimits(); l != (limits{100, 50}) {
		t.Fatalf("the daemon must stay on alternative limits: %+v", l)
	}
	h.patch("/api/v1/settings", `{"values":{"rstorrent.alt.enabled":false}}`)
	if l := h.daemonLimits(); l != (limits{3000, 500}) {
		t.Fatalf("normal limits not restored exactly: %+v", l)
	}

	// The schedule switches on its edges.
	h.patch("/api/v1/settings", `{"values":{"rstorrent.alt.schedule":"daily 09:00-17:00"}}`)
	day := time.Date(2026, 11, 23, 0, 0, 0, 0, time.Local)
	h.server.altTick(context.Background(), day.Add(10*time.Hour))
	if l := h.daemonLimits(); l != (limits{100, 50}) {
		t.Fatalf("schedule start: %+v", l)
	}
	// A manual change holds until the next edge.
	h.patch("/api/v1/settings", `{"values":{"rstorrent.alt.enabled":false}}`)
	h.server.altTick(context.Background(), day.Add(11*time.Hour))
	if l := h.daemonLimits(); l != (limits{3000, 500}) {
		t.Fatalf("a manual toggle was overridden: %+v", l)
	}
	h.server.altTick(context.Background(), day.Add(18*time.Hour))
	h.server.altTick(context.Background(), day.Add(33*time.Hour)) // next day, 09:00 edge passed
	if l := h.daemonLimits(); l != (limits{100, 50}) {
		t.Fatalf("next start: %+v", l)
	}

	// The state survives a restart.
	cfg := testConfig(t)
	cfg.StateFile = stateFile
	restarted := newTestServer(t, cfg, Options{})
	if v, _ := restarted.state.value(settings.AltDown); v != int64(100) {
		t.Fatalf("restored state %v", v)
	}
	if restarted.state.data.Normal == nil || restarted.state.data.Normal.Down != 3000 {
		t.Fatalf("normal limits lost: %+v", restarted.state.data.Normal)
	}
	data, _ := os.ReadFile(stateFile)
	if info, _ := os.Stat(stateFile); info.Mode().Perm() != 0o600 || !strings.Contains(string(data), "rstorrent.alt.schedule") {
		t.Fatalf("state file %v %s", info.Mode(), data)
	}
}

func TestStatsAndPrefs(t *testing.T) {
	dir := t.TempDir()
	h := newHarness(t, 6, func(c *config.Config) {
		c.Volumes = []config.Volume{{Path: dir, Name: "data"}, {Path: "/no/such/volume", Name: "gone"}}
	})
	h.post("/api/v1/torrents/actions", `{"action":"set_label","label":"iso","selector":{"filter":{},"except":[]}}`)
	h.waitFor(func(s engine.Snapshot) bool { return s.Aggregates.ByLabel["iso"].Count == 6 })
	reply := h.get("/api/v1/stats")
	conforms(t, "Stats", reply.body)
	var stats protocol.Stats
	reply.decode(t, &stats)
	if len(stats.Volumes) != 2 || stats.Volumes[0].Total == nil || *stats.Volumes[0].Total == 0 || stats.Volumes[1].Total != nil {
		t.Fatalf("volumes %+v", stats.Volumes)
	}
	if len(stats.Labels) != 1 || stats.Labels[0].Label != "iso" || stats.Labels[0].Bytes == 0 {
		t.Fatalf("labels %+v", stats.Labels)
	}

	var prefs protocol.Preferences
	h.get("/api/v1/prefs").decode(t, &prefs)
	if prefs.Sort != nil {
		t.Fatalf("fresh prefs %+v", prefs)
	}
	h.patch("/api/v1/prefs", `{"sort":"down","descending":true}`)
	reply = h.patch("/api/v1/prefs", `{"accent":"#2f9dff","filters":{"status":"seeding"},"detailTab":"peers"}`)
	conforms(t, "Preferences", reply.body)
	reply.decode(t, &prefs)
	if *prefs.Sort != "down" || *prefs.Accent != "#2f9dff" || prefs.Filters.Status != "seeding" || *prefs.DetailTab != "peers" {
		t.Fatalf("merged prefs %s", reply.body)
	}
	var replaced protocol.Preferences
	h.do(http.MethodPut, "/api/v1/prefs", strings.NewReader(`{"sidebar":false}`), nil).decode(t, &replaced)
	if replaced.Sort != nil || replaced.Sidebar == nil || *replaced.Sidebar {
		t.Fatalf("PUT replaces: %+v", replaced)
	}
	for _, bad := range []string{`{"accent":"orange"}`, `{"detailTab":"log"}`, `{"filters":{"status":"asleep"}}`, `{"detailHeight":99999}`} {
		if r := h.patch("/api/v1/prefs", bad); r.status != 400 {
			t.Errorf("%s = %d", bad, r.status)
		}
	}

	// Another user has their own preferences.
	if err := h.server.users.Add("bob", "correct horse"); err != nil {
		t.Fatal(err)
	}
	bob, err := http.Post(h.http.URL+"/api/v1/session", "application/json", strings.NewReader(`{"username":"bob","password":"correct horse"}`))
	if err != nil {
		t.Fatal(err)
	}
	bob.Body.Close()
	request, _ := http.NewRequest(http.MethodGet, h.http.URL+"/api/v1/prefs", nil)
	for _, c := range bob.Cookies() {
		if c.Name == auth.CookieName {
			request.AddCookie(c)
		}
	}
	reply2, err := http.DefaultClient.Do(request)
	if err != nil {
		t.Fatal(err)
	}
	defer reply2.Body.Close()
	var bobPrefs protocol.Preferences
	if err := jsonDecode(reply2, &bobPrefs); err != nil || bobPrefs.Sidebar != nil {
		t.Fatalf("bob sees %+v (%v)", bobPrefs, err)
	}
}
