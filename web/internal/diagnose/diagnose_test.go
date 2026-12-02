package diagnose

import (
	"encoding/json"
	"flag"
	"os"
	"path/filepath"
	"testing"
)

var update = flag.Bool("update", false, "rewrite the expected answers in docs/spec/why-cases.json")

type goldenCase struct {
	Name    string   `json:"name"`
	Input   Input    `json:"input"`
	Answers []Answer `json:"answers"`
}

const casesFile = "../../../docs/spec/why-cases.json"

// TestGoldenCases runs every case in docs/spec/why-cases.json. After an
// intended change, run with -update and review the diff: the wording is
// part of the spec.
func TestGoldenCases(t *testing.T) {
	data, err := os.ReadFile(filepath.Clean(casesFile))
	if err != nil {
		t.Fatal(err)
	}
	var cases []goldenCase
	if err := json.Unmarshal(data, &cases); err != nil {
		t.Fatal(err)
	}
	if len(cases) < 20 {
		t.Fatalf("only %d golden cases", len(cases))
	}
	seen := map[string]bool{}
	for i := range cases {
		c := &cases[i]
		got := Diagnose(c.Input)
		if *update {
			c.Answers = got
			continue
		}
		for _, a := range got {
			seen[a.Code] = true
		}
		want, _ := json.Marshal(c.Answers)
		have, _ := json.Marshal(got)
		if string(want) != string(have) {
			t.Errorf("%s:\n want %s\n have %s", c.Name, want, have)
		}
	}
	if *update {
		out, _ := json.MarshalIndent(cases, "", "  ")
		if err := os.WriteFile(filepath.Clean(casesFile), append(out, '\n'), 0o644); err != nil {
			t.Fatal(err)
		}
		return
	}
	// Every rule in the spec has at least one case.
	for _, code := range []string{"checking", "files_missing", "disk_full", "error", "share_limit", "queued", "stopped_unexpectedly",
		"stopped", "paused", "all_skipped", "metadata", "trackers_failing", "no_peers", "no_seeds", "speed_limit", "stalled", "downloading", "seeding"} {
		if !seen[code] {
			t.Errorf("no golden case produces %q", code)
		}
	}
}

func TestAlwaysAnswers(t *testing.T) {
	if got := Diagnose(Input{}); len(got) == 0 {
		t.Fatal("no answer for an empty input")
	}
}

func TestFormatsMatchTheConsole(t *testing.T) {
	for n, want := range map[uint64]string{980: "980 B", 1536: "1.50 KiB", 44_800 * 1 << 20 / 1000: "44.8 MiB", 212 << 30: "212 GiB", 1048575: "1.00 MiB"} {
		if got := bytes(n); got != want {
			t.Errorf("bytes(%d) = %q, want %q", n, got, want)
		}
	}
	for s, want := range map[uint32]string{42: "42s", 252: "4m 12s", 5*3600 + 180: "5h 03m", 2*86400 + 4*3600 + 50: "2d 04h"} {
		if got := duration(s); got != want {
			t.Errorf("duration(%d) = %q, want %q", s, got, want)
		}
	}
}
