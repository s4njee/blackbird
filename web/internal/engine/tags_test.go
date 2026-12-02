package engine

import (
	"strings"
	"testing"
)

func TestTagRules(t *testing.T) {
	for _, bad := range []string{"", " iso", "iso ", "a,b", "tab\there", strings.Repeat("x", MaxTagLen+1)} {
		if ValidTag(bad) == nil {
			t.Errorf("accepted %q", bad)
		}
	}
	for _, good := range []string{"iso", "Linux ISOs", "4K", "日本語", strings.Repeat("x", MaxTagLen)} {
		if err := ValidTag(good); err != nil {
			t.Errorf("refused %q: %v", good, err)
		}
	}
	got, err := NormalizeTags([]string{"linux", "ISO", "iso", "linux", "Archive"})
	if err != nil || JoinTags(got) != "Archive,ISO,iso,linux" {
		t.Fatalf("normalized %v %v", got, err)
	}
	many := make([]string, MaxTags+1)
	for i := range many {
		many[i] = strings.Repeat("t", i+1)
	}
	if _, err := NormalizeTags(many); err == nil {
		t.Fatal("accepted more than MaxTags")
	}
}

func TestStoredTagsAreReadLeniently(t *testing.T) {
	// Another client may have written spaces, duplicates or junk.
	if got := canonicalTags(" linux, iso,,iso,\tbad\x01,linux "); got != "iso,linux" {
		t.Fatalf("canonical %q", got)
	}
	if got := canonicalTags(""); got != "" {
		t.Fatalf("empty %q", got)
	}
}

func TestTagCommandsApplyToCurrentTags(t *testing.T) {
	for _, tc := range []struct {
		action  Action
		current string
		change  []string
		want    string
	}{
		{AddTags, "iso", []string{"linux"}, "iso,linux"},
		{AddTags, "iso,linux", []string{"iso"}, "iso,linux"},
		{RemoveTags, "iso,linux", []string{"iso", "absent"}, "linux"},
		{SetTags, "iso,linux", []string{"seedbox"}, "seedbox"},
		{SetTags, "iso", nil, ""},
	} {
		got, err := tagsAfter(tc.action, tc.current, tc.change)
		if err != nil || got != tc.want {
			t.Errorf("%s %q + %v = %q %v, want %q", tc.action, tc.current, tc.change, got, err, tc.want)
		}
	}
	full := make([]string, MaxTags)
	for i := range full {
		full[i] = strings.Repeat("t", i+1)
	}
	if _, err := tagsAfter(AddTags, JoinTags(full), []string{"one-more"}); err == nil {
		t.Fatal("added past MaxTags")
	}
}
