package api

import (
	"archive/zip"
	"bytes"
	"context"
	"fmt"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"blackbird/web/internal/config"
	"blackbird/web/internal/engine"
	"blackbird/web/internal/extract"
)

func TestAutoExtractWorkflow(t *testing.T) {
	if zip, _ := extract.Available(); !zip {
		t.Skip("requires bsdtar")
	}
	root := t.TempDir()
	input, output := filepath.Join(root, "incoming"), filepath.Join(root, "extracted")
	for _, dir := range []string{input, output} {
		if err := os.Mkdir(dir, 0o700); err != nil {
			t.Fatal(err)
		}
	}
	h := newHarness(t, 0, func(c *config.Config) { c.DownloadRoots = []string{root} })
	put := func(dir string, enabled bool) response {
		return h.do(http.MethodPut, "/api/v1/autoextract", strings.NewReader(fmt.Sprintf(
			`{"enabled":%t,"directory":%q,"labels":["extract-me"],"byLabel":true,"byTorrent":false}`, enabled, dir,
		)), nil)
	}
	if r := put(t.TempDir(), true); r.status != 400 {
		t.Fatalf("accepted output outside download roots: %d %s", r.status, r.body)
	}
	if r := put(output, true); r.status != 200 {
		t.Fatalf("settings: %d %s", r.status, r.body)
	}
	client, err := h.server.daemon.Client(t.Context())
	if err != nil {
		t.Fatal(err)
	}
	// Extraction starts after opt-in, not as a backfill. The daemon uses
	// second-resolution completion timestamps.
	h.waitFor(func(engine.Snapshot) bool {
		value, err := client.Call(t.Context(), "system.time", "")
		n, ok := value.(int64)
		return err == nil && ok && n > h.server.extract.data.Since
	})
	filename := "fixture.zip"
	var payload bytes.Buffer
	writer := zip.NewWriter(&payload)
	file, err := writer.Create("contents.txt")
	if err != nil {
		t.Fatal(err)
	}
	if _, err := file.Write([]byte("unattended")); err != nil {
		t.Fatal(err)
	}
	if err := writer.Close(); err != nil {
		t.Fatal(err)
	}
	original := filepath.Join(input, filename)
	if err := os.WriteFile(original, payload.Bytes(), 0o600); err != nil {
		t.Fatal(err)
	}
	meta, hash := realTorrent(filename, payload.Bytes())
	reply := addResult(t, h.upload(fmt.Sprintf(`{"directory":%q,"skipHashCheck":true,"start":false,"label":"extract-me"}`, input),
		map[string][]byte{"fixture.torrent": meta}))
	if len(reply.Accepted) != 1 {
		t.Fatalf("load archive torrent: %+v", reply)
	}
	h.waitFor(func(s engine.Snapshot) bool {
		r, ok := h.torrent(hash)
		return ok && r.Flags.Has(engine.HasStatic|engine.Complete)
	})
	if _, err := client.Call(t.Context(), "d.custom.set", hash, "rstorrent.move_to", input); err != nil {
		t.Fatal(err)
	}
	if err := h.server.scanExtractions(t.Context()); err != nil {
		t.Fatal(err)
	}
	if !h.server.processExtraction(t.Context()) {
		t.Fatal("completion did not create an AutoExtract job")
	}
	var status struct{ Jobs []extractJob }
	h.get("/api/v1/autoextract").decode(t, &status)
	if len(status.Jobs) != 1 || status.Jobs[0].State != "waiting" {
		t.Fatalf("expected a final-move wait, got %+v", status.Jobs)
	}
	if _, err := os.Stat(filepath.Join(output, "extract-me")); !os.IsNotExist(err) {
		t.Fatal("created output before the move finished")
	}
	if _, err := client.Call(t.Context(), "d.custom.set", hash, "rstorrent.move_to", ""); err != nil {
		t.Fatal(err)
	}
	ctx, cancel := context.WithCancel(t.Context())
	defer cancel()
	go h.server.runExtraction(ctx) // no WebSocket or browser session is required
	path := filepath.Join(output, "extract-me", "fixture", "contents.txt")
	h.waitFor(func(engine.Snapshot) bool {
		data, err := os.ReadFile(path)
		return err == nil && string(data) == "unattended"
	})
	h.waitFor(func(engine.Snapshot) bool {
		h.get("/api/v1/autoextract").decode(t, &status)
		return len(status.Jobs) == 1 && status.Jobs[0].State == "done"
	})
	reopened, err := openExtraction(h.server.extract.path)
	if err != nil || reopened.data.Jobs[status.Jobs[0].ID].State != "done" {
		t.Fatalf("could not recover the completed job: %v", err)
	}
	if r := h.post("/api/v1/torrents/"+hash+"/extract", `{"indexes":[0]}`); r.status != 202 {
		t.Fatalf("manual extraction: %d %s", r.status, r.body)
	}
	h.waitFor(func(engine.Snapshot) bool {
		h.get("/api/v1/autoextract").decode(t, &status)
		return len(status.Jobs) == 2 && status.Jobs[0].State == "done" && status.Jobs[1].State == "done"
	})
	if after, err := os.ReadFile(original); err != nil || !bytes.Equal(after, payload.Bytes()) {
		t.Fatal("the download payload was changed or removed")
	}
}
