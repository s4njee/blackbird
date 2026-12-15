package api

import (
	"fmt"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"sync/atomic"
	"testing"
	"time"

	"blackbird/web/internal/config"
	"blackbird/web/internal/engine"
	"blackbird/web/internal/support"
	"blackbird/web/protocol"
)

func TestSystemLogFiltersPersistsAndExportsOnlySafeSummaries(t *testing.T) {
	h := newHarness(t, 0, nil)
	h.server.log.Info("audit", "action", "save-settings", "user", "some-user", "password", "secret-value")
	h.server.journal.Append(protocol.SystemLogEntry{
		At: time.Now(), Source: "automation", Level: "error", Summary: "AutoExtract job outcome",
		Message: "Failed to read /private/show.zip at https://tracker.example/announce?passkey=password-private",
		Hash:    strings.Repeat("A", 40), JobID: "job-private",
	})
	reply := h.get("/api/v1/system-log?source=automation&level=error&q=show.zip")
	if reply.status != 200 {
		t.Fatalf("system log: %d %s", reply.status, reply.body)
	}
	conforms(t, "SystemLog", reply.body)
	var log protocol.SystemLog
	reply.decode(t, &log)
	if len(log.Entries) != 1 || log.Entries[0].JobID != "job-private" || !strings.Contains(log.HostLog, "External") ||
		strings.Contains(log.Entries[0].Message, "password-private") {
		t.Fatalf("unexpected log %+v", log)
	}
	j := support.Open(h.server.cfg.StateFile + ".system-log")
	retained, err := j.Recent()
	if err != nil || !strings.Contains(retained[len(retained)-1].Message, "show.zip") {
		t.Fatal("failure was not retained", err)
	}
	export := h.get("/api/v1/system-log?source=automation&export=1&limit=1")
	if export.status != 200 || !strings.Contains(string(export.body), "AutoExtract job outcome") {
		t.Fatalf("export = %d %s", export.status, export.body)
	}
	for _, s := range []string{"tracker.example", "private", "show.zip", strings.Repeat("A", 40)} {
		if strings.Contains(string(export.body), s) {
			t.Fatalf("export leaked %q: %s", s, export.body)
		}
	}
}

func TestDiagnosticsDistinguishesStorageHooksAndExplicitPortCheck(t *testing.T) {
	var lookups atomic.Int64
	external := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		lookups.Add(1)
		fmt.Fprint(w, `{"open":true}`)
	}))
	defer external.Close()
	h := newHarness(t, 0, func(cfg *config.Config) { cfg.PortCheck.ExternalURL = external.URL + "/{port}" })
	h.waitFor(func(s engine.Snapshot) bool { return s.Global.ListenPort > 0 })
	check := func() protocol.DiagnosticReport {
		t.Helper()
		r := h.get("/api/v1/diagnostics")
		if r.status != 200 {
			t.Fatalf("diagnostics = %d %s", r.status, r.body)
		}
		conforms(t, "DiagnosticReport", r.body)
		var out protocol.DiagnosticReport
		r.decode(t, &out)
		return out
	}
	find := func(d protocol.DiagnosticReport, id string) protocol.DiagnosticCheck {
		for _, c := range d.Checks {
			if c.ID == id {
				return c
			}
		}
		t.Fatalf("missing diagnostic %s", id)
		return protocol.DiagnosticCheck{}
	}
	got := check()
	if find(got, "rpc").Status != "pass" || find(got, "roots").Status != "unavailable" ||
		find(got, "move-hooks").Status != "warning" || !got.ExternalPortCheck || lookups.Load() != 0 {
		t.Fatalf("initial diagnostics %+v, external calls %d", got.Checks, lookups.Load())
	}
	if err := h.server.installMoveRule(t.Context()); err != nil {
		t.Fatal(err)
	}
	if passed := find(check(), "move-hooks"); passed.Status != "pass" {
		t.Fatalf("installed hooks %+v", passed)
	}
	if reply := h.post("/api/v1/diagnostics/port", ""); reply.status != 200 || lookups.Load() != 1 {
		t.Fatalf("explicit port check %d %s, calls %d", reply.status, reply.body, lookups.Load())
	}
}

func TestDiagnosticsReportsMissingDirectoriesButRedactsTheirPaths(t *testing.T) {
	root := filepath.Join(t.TempDir(), "private-mount")
	if err := os.Mkdir(root, 0700); err != nil {
		t.Fatal(err)
	}
	h := newHarness(t, 0, func(cfg *config.Config) { cfg.DownloadRoots = []string{root} })
	if err := os.Remove(root); err != nil {
		t.Fatal(err)
	}
	var out protocol.DiagnosticReport
	h.get("/api/v1/diagnostics").decode(t, &out)
	var seen bool
	for _, c := range out.Checks {
		if c.ID == "root-0" {
			seen = c.Status == "failure" && strings.Contains(c.Evidence, root)
		}
	}
	if !seen || strings.Contains(out.Redacted, "private-mount") || strings.Contains(out.Redacted, h.server.cfg.Daemon.URL) {
		t.Fatalf("unexpected report %+v", out)
	}
}

func TestOperatorRoutesRequireSignInAndAdmin(t *testing.T) {
	h := newHarness(t, 0, nil)
	for _, path := range []string{"/api/v1/system-log", "/api/v1/diagnostics"} {
		w := httptest.NewRecorder()
		h.server.Handler().ServeHTTP(w, httptest.NewRequest("GET", path, nil))
		if w.Code != http.StatusUnauthorized {
			t.Fatalf("%s responded %d", path, w.Code)
		}
	}
	w := httptest.NewRecorder()
	admin(func(http.ResponseWriter, *http.Request) { t.Error("non-admin reached operator handler") })(w, httptest.NewRequest("GET", "/", nil))
	if w.Code != http.StatusForbidden {
		t.Fatalf("admin guard returned %d", w.Code)
	}
}

func TestDiagnosticsInspectsStockRtorrentHooksWithoutInstallingThem(t *testing.T) {
	h := newManagedHarness(t)
	if state, _ := h.server.checkMoveHooks(t.Context()); state != "warning" {
		t.Fatalf("fresh stock daemon reported %s", state)
	}
	if state, _ := h.server.checkMoveHooks(t.Context()); state != "warning" {
		t.Fatalf("read-only probe changed stock daemon: %s", state)
	}
	if err := h.server.installMoveRule(t.Context()); err != nil {
		t.Fatal(err)
	}
	if state, explanation := h.server.checkMoveHooks(t.Context()); state != "pass" {
		t.Fatalf("stock handlers reported %s: %s", state, explanation)
	}
}
