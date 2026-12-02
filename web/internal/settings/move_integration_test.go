//go:build integration

package settings

import (
	"context"
	"crypto/rand"
	"crypto/sha1"
	"encoding/hex"
	"fmt"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"testing"
	"time"

	"rstorrent/web/internal/rpc"
)

// TestMoveRuleDocker runs the move rule (E26.1) in rtorrent 0.15.7 from
// docker/rtorrent-0.15. The harness has no peers, so a download can't
// really finish; the test fires event.download.finished on complete
// torrents itself, which runs exactly the handlers rtorrent runs when a
// download completes. A recheck fires event.download.hash_done for real.
//
//	go test ./internal/settings -tags integration -run MoveRuleDocker -v
//
// RSTORRENT_SCGI_URL selects the daemon (default scgi://127.0.0.1:15000);
// RSTORRENT_DOWNLOADS is its /downloads folder on this machine (default
// the harness's run/downloads). The test installs the rule under its own
// names and removes its handlers and torrents afterwards.
func TestMoveRuleDocker(t *testing.T) {
	address := os.Getenv("RSTORRENT_SCGI_URL")
	if address == "" {
		address = "scgi://127.0.0.1:15000"
	}
	host := os.Getenv("RSTORRENT_DOWNLOADS")
	if host == "" {
		host = "../../../docker/rtorrent-0.15/run/downloads"
	}
	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Minute)
	defer cancel()
	endpoint, err := rpc.ParseEndpoint(address)
	if err != nil {
		t.Fatal(err)
	}
	transport, err := rpc.NewTransport(endpoint, rpc.TransportOptions{})
	if err != nil {
		t.Fatal(err)
	}
	client, err := rpc.Connect(ctx, transport, rpc.Auto, nil)
	if err != nil {
		t.Skipf("no rtorrent at %s: %v", address, err)
	}
	call := func(method string, params ...any) any {
		t.Helper()
		value, err := client.Call(ctx, method, params...)
		if err != nil {
			t.Fatalf("%s %v: %v", method, params, err)
		}
		return value
	}

	id := randomID()
	dir := "move-" + id
	local := filepath.Join(host, dir)
	if err := os.MkdirAll(filepath.Join(local, "incoming"), 0o755); err != nil {
		t.Skipf("can't write the daemon's downloads folder %s: %v", host, err)
	}
	t.Cleanup(func() { os.RemoveAll(local) })
	daemon := "/downloads/" + dir

	// The rule, installed from its rc lines (checking they parse) under this test's names.
	rule := moveRule{version: "it" + id, handler: "rstorrent_move_it" + id}
	rc := filepath.Join(local, "rule.rc")
	if err := os.WriteFile(rc, []byte(rule.rc(daemon+"/done/{label}")), 0o644); err != nil {
		t.Fatal(err)
	}
	call("import", "", daemon+"/rule.rc")
	t.Cleanup(func() {
		for _, h := range rule.handlers() {
			client.Call(context.Background(), "method.set_key", "", h[0], rule.handler)
		}
	})
	if got := call(rule.name("prefix"), ""); got != daemon+"/done/" {
		t.Fatalf("prefix after import: %v", got)
	}
	// Installing over RPC as well is harmless: names that exist fault, handlers are replaced.
	for _, c := range rule.install() {
		client.Call(ctx, c.Method, c.Params...)
	}

	load := func(name string, files map[string]int, label string, start bool, extra ...string) string {
		t.Helper()
		data, hash := makeTorrent(t, filepath.Join(local, "incoming"), name, files)
		file := filepath.Join(local, name+".torrent")
		if err := os.WriteFile(file, data, 0o644); err != nil {
			t.Fatal(err)
		}
		command := "load.verbose"
		if start {
			command = "load.start_verbose"
		}
		args := append([]any{"", daemon + "/" + name + ".torrent", "d.directory.set=" + daemon + "/incoming", "d.custom1.set=" + label}, toAny(extra)...)
		call(command, args...)
		t.Cleanup(func() { client.Call(context.Background(), "d.erase", hash) })
		if start {
			waitFor(t, func() bool {
				complete, err := client.Call(ctx, "d.complete", hash)
				return err == nil && complete == int64(1)
			}, name+" to finish its hash check")
		}
		return hash
	}
	field := func(hash, method string, params ...any) any { return call(method, append([]any{hash}, params...)...) }
	exists := func(path string) bool { _, err := os.Stat(filepath.Join(local, path)); return err == nil }

	single := load("single-"+id, map[string]int{"": 40_000}, "TV", true)
	multi := load("multi-"+id, map[string]int{"a.bin": 20_000, "sub/b.bin": 30_000}, "TV", true)

	t.Run("a finished download moves to the label folder and keeps seeding", func(t *testing.T) {
		for _, hash := range []string{single, multi} {
			field(hash, "event.download.finished")
			waitFor(t, func() bool { return field(hash, "d.custom", "rstorrent.moved") == daemon+"/done/TV" }, "the move")
			waitFor(t, func() bool { return field(hash, "d.is_active") == int64(1) }, "the restart")
		}
		if !exists("done/TV/single-"+id) || !exists("done/TV/multi-"+id+"/sub/b.bin") || exists("incoming/single-"+id) {
			t.Fatal("data not moved")
		}
		if dir := field(multi, "d.directory"); dir != daemon+"/done/TV/multi-"+id {
			t.Fatalf("multi-file directory %v", dir)
		}
		// rtorrent agrees the data is there.
		field(single, "d.check_hash")
		waitFor(t, func() bool {
			return field(single, "d.complete") == int64(1) && field(single, "d.is_hash_checking") == int64(0)
		}, "the recheck")
	})

	t.Run("a torrent added with move_to and complete data moves after its first check (E31.3)", func(t *testing.T) {
		added := load("added-"+id, map[string]int{"x.bin": 20_000}, "", false, "d.custom.set=rstorrent.move_to,"+daemon+"/ready")
		field(added, "d.start")
		waitFor(t, func() bool { return field(added, "d.custom", "rstorrent.moved") == daemon+"/ready" }, "the move")
		waitFor(t, func() bool { return field(added, "d.is_active") == int64(1) && field(added, "d.complete") == int64(1) }, "seeding")
		if !exists("ready/added-" + id + "/x.bin") {
			t.Fatal("data not moved")
		}
	})

	t.Run("a stopped torrent's own move_to applies when a recheck completes, and it stays stopped", func(t *testing.T) {
		stopped := load("stopped-"+id, map[string]int{"": 10_000}, "", true)
		field(stopped, "d.stop")
		field(stopped, "d.close")
		field(stopped, "d.custom.set", "rstorrent.move_to", daemon+"/final")
		field(stopped, "d.check_hash")
		waitFor(t, func() bool { return field(stopped, "d.custom", "rstorrent.moved") == daemon+"/final" }, "the move")
		if field(stopped, "d.state") != int64(0) || field(stopped, "d.custom", "rstorrent.move_to") != "" || !exists("final/stopped-"+id) {
			t.Fatal("moved torrent should stay stopped with move_to cleared")
		}
	})

	t.Run("an existing destination isn't overwritten; the torrent keeps seeding where it is", func(t *testing.T) {
		clash := load("clash-"+id, map[string]int{"": 10_000}, "", true)
		os.MkdirAll(filepath.Join(local, "taken"), 0o755)
		os.WriteFile(filepath.Join(local, "taken", "clash-"+id), []byte("someone else's"), 0o644)
		field(clash, "d.custom.set", "rstorrent.move_to", daemon+"/taken")
		field(clash, "event.download.finished")
		waitFor(t, func() bool { return field(clash, "d.custom", "rstorrent.move_error") == daemon+"/taken" }, "the failure")
		waitFor(t, func() bool { return field(clash, "d.is_active") == int64(1) }, "the restart")
		if field(clash, "d.directory") != daemon+"/incoming" || field(clash, "d.custom", "rstorrent.move_to") != "" || !exists("incoming/clash-"+id) {
			t.Fatal("a failed move must leave the torrent where it was, with move_to cleared")
		}
	})

	t.Run("without a template or move_to nothing moves", func(t *testing.T) {
		call(rule.name("prefix")+".set", "", "")
		field(single, "event.download.finished")
		time.Sleep(time.Second)
		if field(single, "d.directory") != daemon+"/done/TV" {
			t.Fatal("moved without a template")
		}
	})
}

func toAny(s []string) []any {
	out := make([]any, len(s))
	for i, v := range s {
		out[i] = v
	}
	return out
}

func randomID() string {
	b := make([]byte, 4)
	rand.Read(b)
	return hex.EncodeToString(b)
}

func waitFor(t *testing.T, ok func() bool, what string) {
	t.Helper()
	deadline := time.Now().Add(20 * time.Second)
	for !ok() {
		if time.Now().After(deadline) {
			t.Fatalf("timed out waiting for %s", what)
		}
		time.Sleep(200 * time.Millisecond)
	}
}

// makeTorrent writes a torrent's data under dir and returns the .torrent
// and its info-hash. files maps paths inside the torrent to sizes; a single
// "" entry makes a single-file torrent.
func makeTorrent(t *testing.T, dir, name string, files map[string]int) ([]byte, string) {
	t.Helper()
	const pieceLength = 16384
	paths := make([]string, 0, len(files))
	for path := range files {
		paths = append(paths, path)
	}
	sort.Strings(paths)
	var all []byte
	var list []string
	for _, path := range paths {
		data := make([]byte, files[path])
		rand.Read(data)
		target := filepath.Join(dir, name)
		if path != "" {
			target = filepath.Join(dir, name, path)
		}
		os.MkdirAll(filepath.Dir(target), 0o755)
		if err := os.WriteFile(target, data, 0o644); err != nil {
			t.Fatal(err)
		}
		all = append(all, data...)
		if path != "" {
			parts := strings.Split(path, "/")
			var encoded []string
			for _, p := range parts {
				encoded = append(encoded, fmt.Sprintf("%d:%s", len(p), p))
			}
			list = append(list, fmt.Sprintf("d6:lengthi%de4:pathl%see", len(data), strings.Join(encoded, "")))
		}
	}
	var pieces []byte
	for start := 0; start < len(all); start += pieceLength {
		sum := sha1.Sum(all[start:min(start+pieceLength, len(all))])
		pieces = append(pieces, sum[:]...)
	}
	var info string
	if len(list) == 0 {
		info = fmt.Sprintf("d6:lengthi%de4:name%d:%s12:piece lengthi%de6:pieces%d:%se", len(all), len(name), name, pieceLength, len(pieces), pieces)
	} else {
		info = fmt.Sprintf("d5:filesl%se4:name%d:%s12:piece lengthi%de6:pieces%d:%se", strings.Join(list, ""), len(name), name, pieceLength, len(pieces), pieces)
	}
	sum := sha1.Sum([]byte(info))
	return []byte("d8:announce17:http://t.invalid/4:info" + info + "e"), strings.ToUpper(hex.EncodeToString(sum[:]))
}
