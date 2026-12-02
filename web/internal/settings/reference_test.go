package settings

import (
	"fmt"
	"strings"
	"testing"

	"blackbird/web/internal/docsref"
)

// TestSettingsReference renders docs-site/reference/settings.md from the
// catalogue (plan E37.3).
func TestSettingsReference(t *testing.T) {
	var b strings.Builder
	b.WriteString(`# Settings

What the console's Settings page changes. Most settings live in rtorrent itself (the command is listed); the rest Blackbird keeps. Change them in **Settings**, or over the API with ` + "`PATCH /api/v1/settings`" + ` and the ID. With the rtorrent Blackbird runs, they are saved for its next start.

`)
	titles := map[string]string{"connection": "Connection", "bandwidth": "Bandwidth", "directories": "Directories", "queue": "Queue and seeding"}
	var order []string
	for _, k := range Catalogue {
		if !containsString(order, k.Section) {
			order = append(order, k.Section)
		}
	}
	for _, section := range order {
		title := titles[section]
		if title == "" {
			t.Errorf("section %q has no title", section)
			title = section
		}
		fmt.Fprintf(&b, "## %s\n\n| Setting | ID | Value | Kept by | Notes |\n|---|---|---|---|---|\n", title)
		for _, k := range Catalogue {
			if k.Section != section {
				continue
			}
			keeper := "Blackbird"
			if !k.Server {
				keeper = "rtorrent"
				if k.Setter != "" {
					keeper += fmt.Sprintf(" (`%s`)", k.Setter)
				}
			}
			fmt.Fprintf(&b, "| %s | `%s` | %s | %s | %s |\n", strings.TrimPrefix(k.Label, "…"), k.ID, valueText(k), keeper, cell(k.Hint))
		}
		b.WriteString("\n")
	}
	docsref.Check(t, "settings.md", b.String())
}

func valueText(k Key) string {
	switch k.Kind {
	case Boolean:
		return "on or off"
	case Choice:
		labels := make([]string, len(k.Options))
		for i, o := range k.Options {
			labels[i] = fmt.Sprintf("`%s` (%s)", o.Value, o.Label)
		}
		return strings.Join(labels, ", ")
	case Integer:
		unit := ""
		if k.Unit != "" {
			unit = " " + k.Unit
		}
		return fmt.Sprintf("%d to %d%s", k.Min, k.Max, unit)
	case Text:
		if k.Path {
			return "an absolute path"
		}
		return "text"
	}
	return string(k.Kind)
}

func cell(s string) string { return strings.ReplaceAll(s, "|", "\\|") }

func containsString(list []string, s string) bool {
	for _, x := range list {
		if x == s {
			return true
		}
	}
	return false
}
