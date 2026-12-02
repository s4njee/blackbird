package settings

import (
	"flag"
	"os"
	"strings"
	"testing"
)

var update = flag.Bool("update", false, "rewrite docs/spec/move-rule.txt")

// moveGolden lists the rule's methods and handlers, one per line, as both
// clients must install them (docs/spec/move-rule.txt).
func moveGolden() string {
	var b strings.Builder
	for _, m := range MoveMethods() {
		b.WriteString(m.Name + "\t" + m.Body + "\n")
	}
	for _, h := range MoveHandlers() {
		b.WriteString(h[0] + " " + MoveHandler + "\t" + h[1] + "\n")
	}
	return b.String()
}

func TestMoveRuleMatchesTheSharedSpec(t *testing.T) {
	const path = "../../../docs/spec/move-rule.txt"
	if *update {
		if err := os.WriteFile(path, []byte(moveGolden()), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	want, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	if got := moveGolden(); got != string(want) {
		t.Fatalf("the rule differs from %s; run with -update after an intended change\n%s", path, got)
	}
}

// The rc lines for a sample template, which the desktop must render the same.
func TestMoveRCMatchesTheSharedSpec(t *testing.T) {
	const path = "../../../docs/spec/move-rule.rc"
	got := MoveRC("/downloads/completed/{label}")
	if *update {
		if err := os.WriteFile(path, []byte(got), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	want, err := os.ReadFile(path)
	if err != nil || got != string(want) {
		t.Fatalf("rc differs from %s (%v); run with -update after an intended change\n%s", path, err, got)
	}
}

func TestMoveTemplates(t *testing.T) {
	for template, want := range map[string][3]any{
		"":                             {"", "", false},
		"/downloads/completed/{label}": {"/downloads/completed/", "", true},
		"/downloads/{label}/done":      {"/downloads/", "/done", true},
		"/downloads/completed":         {"/downloads/completed", "", false},
	} {
		prefix, suffix, label, err := SplitMoveTemplate(template)
		if err != nil || prefix != want[0] || suffix != want[1] || label != want[2] {
			t.Errorf("%q: %q %q %v %v", template, prefix, suffix, label, err)
		}
		if back := MoveTemplateOf(prefix, suffix, label); back != template {
			t.Errorf("%q came back as %q", template, back)
		}
	}
	for _, bad := range []string{"relative/{label}", "/a/{label}/{label}", "/a/../b", "/a/{lab}", "/a/b/"} {
		if _, _, _, err := SplitMoveTemplate(bad); err == nil {
			t.Errorf("%q accepted", bad)
		}
	}
	if MoveRC("") != "" || !strings.Contains(MoveRC("/d/{label}"), "method.set_key = event.download.finished, rstorrent_move, \"rstorrent.move.v1.run=\"") {
		t.Fatalf("rc:\n%s", MoveRC("/d/{label}"))
	}
}
