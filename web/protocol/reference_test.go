package protocol

import (
	"encoding/json"
	"fmt"
	"os"
	"path"
	"regexp"
	"sort"
	"strings"
	"testing"

	"blackbird/web/internal/docsref"
)

// Links in the copied pages point at the repository on GitHub.
const repositoryBlob = "https://github.com/s4njee/blackbird/blob/main/"

var relativeLink = regexp.MustCompile(`\]\(([^)#:]+)(#[^)]*)?\)`)

// copyPage rewrites a repository document's relative links for the site.
func copyPage(source, from string) string {
	return relativeLink.ReplaceAllStringFunc(source, func(link string) string {
		m := relativeLink.FindStringSubmatch(link)
		return "](" + repositoryBlob + path.Clean(path.Join(from, m[1])) + m[2] + ")"
	})
}

// TestAPIReference renders docs-site/reference/api.md from protocol.md and
// the schema's definitions, and docs-site/reference/qbittorrent.md from the
// qBittorrent API spec (plan E37.3).
func TestAPIReference(t *testing.T) {
	text, err := os.ReadFile("protocol.md")
	if err != nil {
		t.Fatal(err)
	}
	page := copyPage(string(text), "web/protocol")
	page = strings.Replace(page, "# Blackbird live protocol v0", "# HTTP and live API", 1)

	raw, err := os.ReadFile("schema.json")
	if err != nil {
		t.Fatal(err)
	}
	var schema struct {
		Definitions map[string]map[string]any `json:"definitions"`
	}
	if err := json.Unmarshal(raw, &schema); err != nil {
		t.Fatal(err)
	}
	names := make([]string, 0, len(schema.Definitions))
	for name := range schema.Definitions {
		names = append(names, name)
	}
	sort.Strings(names)
	var b strings.Builder
	b.WriteString(page)
	b.WriteString("\n## Types\n\nEvery type the API sends or accepts, from [schema.json](" + repositoryBlob + "web/protocol/schema.json). Fields marked * are always present.\n")
	for _, name := range names {
		def := schema.Definitions[name]
		fmt.Fprintf(&b, "\n### %s\n\n", name)
		if d, ok := def["description"].(string); ok {
			b.WriteString(d + "\n\n")
		}
		props, _ := def["properties"].(map[string]any)
		if len(props) == 0 {
			fmt.Fprintf(&b, "%s.\n", typeText(def))
			continue
		}
		required := map[string]bool{}
		if list, ok := def["required"].([]any); ok {
			for _, r := range list {
				required[fmt.Sprint(r)] = true
			}
		}
		fields := make([]string, 0, len(props))
		for field := range props {
			fields = append(fields, field)
		}
		sort.Strings(fields)
		b.WriteString("| Field | Type | Description |\n|---|---|---|\n")
		for _, field := range fields {
			prop, _ := props[field].(map[string]any)
			mark := ""
			if required[field] {
				mark = "*"
			}
			description, _ := prop["description"].(string)
			fmt.Fprintf(&b, "| `%s`%s | %s | %s |\n", field, mark, strings.ReplaceAll(typeText(prop), "|", "\\|"), strings.ReplaceAll(description, "|", "\\|"))
		}
	}
	docsref.Check(t, "api.md", b.String())

	spec, err := os.ReadFile("../../docs/spec/qbittorrent-api.md")
	if err != nil {
		t.Fatal(err)
	}
	docsref.Check(t, "qbittorrent.md", copyPage(string(spec), "docs/spec"))
}

// typeText describes a JSON Schema type briefly.
func typeText(s map[string]any) string {
	if ref, ok := s["$ref"].(string); ok {
		name := strings.TrimPrefix(ref, "#/definitions/")
		return "[" + name + "](#" + strings.ToLower(name) + ")"
	}
	if values, ok := s["enum"].([]any); ok {
		parts := make([]string, len(values))
		for i, v := range values {
			parts[i] = fmt.Sprintf("`%v`", v)
		}
		return "one of " + strings.Join(parts, ", ")
	}
	for _, key := range []string{"oneOf", "anyOf"} {
		if options, ok := s[key].([]any); ok {
			parts := make([]string, len(options))
			for i, o := range options {
				m, _ := o.(map[string]any)
				parts[i] = typeText(m)
			}
			return strings.Join(parts, " or ")
		}
	}
	switch t := s["type"].(type) {
	case string:
		switch t {
		case "array":
			items, _ := s["items"].(map[string]any)
			return "list of " + typeText(items)
		case "object":
			if extra, ok := s["additionalProperties"].(map[string]any); ok {
				return "map of " + typeText(extra)
			}
			return "object"
		}
		return t
	case []any:
		parts := make([]string, len(t))
		for i, p := range t {
			parts[i] = fmt.Sprint(p)
		}
		return strings.Join(parts, " or ")
	}
	return "any"
}
