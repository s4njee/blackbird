package config

import (
	"fmt"
	"go/ast"
	"go/parser"
	"go/token"
	"path/filepath"
	"reflect"
	"strings"
	"testing"

	"blackbird/web/internal/docsref"
)

// TestConfigReference renders docs-site/reference/config.md from the config
// structs and their comments (plan E37.3).
func TestConfigReference(t *testing.T) {
	fset := token.NewFileSet()
	sources, err := filepath.Glob("*.go")
	if err != nil {
		t.Fatal(err)
	}
	structs := map[string]*ast.StructType{}
	for _, source := range sources {
		if strings.HasSuffix(source, "_test.go") {
			continue
		}
		file, err := parser.ParseFile(fset, source, nil, parser.ParseComments)
		if err != nil {
			t.Fatal(err)
		}
		ast.Inspect(file, func(n ast.Node) bool {
			if spec, ok := n.(*ast.TypeSpec); ok {
				if s, ok := spec.Type.(*ast.StructType); ok {
					structs[spec.Name.Name] = s
				}
			}
			return true
		})
	}

	var b strings.Builder
	b.WriteString(`# config.toml

Every setting of the web server and the rtorrent it runs. ` + "`blackbird init`" + ` writes a starting file; ` + "`blackbird config check`" + ` explains any mistake. The file lives at ` + "`~/.config/blackbird/config.toml`" + ` (` + "`$XDG_CONFIG_HOME`" + `, or the platform's equivalent) unless ` + "`--config`" + ` names another. Relative paths are relative to the file.

`)
	type section struct {
		name, typeName string
		array          bool
	}
	var sections []section
	b.WriteString("## Top level\n\n")
	writeFields(&b, structs, "Config", func(name, typeName string, array bool) {
		sections = append(sections, section{name, typeName, array})
	})
	for _, s := range sections {
		if s.array {
			fmt.Fprintf(&b, "\n## [[%s]]\n\n", s.name)
		} else {
			fmt.Fprintf(&b, "\n## [%s]\n\n", s.name)
		}
		writeFields(&b, structs, s.typeName, func(name, typeName string, array bool) {
			t.Errorf("nested table %s.%s isn't rendered", s.name, name)
		})
	}
	docsref.Check(t, "config.md", b.String())
}

// writeFields writes one table's keys; struct-typed fields are passed to
// table to become sections of their own.
func writeFields(b *strings.Builder, structs map[string]*ast.StructType, name string, table func(name, typeName string, array bool)) {
	b.WriteString("| Key | Type | Description |\n|---|---|---|\n")
	for _, field := range structs[name].Fields.List {
		if field.Tag == nil || len(field.Names) == 0 {
			continue
		}
		key := reflect.StructTag(strings.Trim(field.Tag.Value, "`")).Get("toml")
		if key == "" || key == "-" {
			continue
		}
		typeName, array, isStruct := describeType(field.Type, structs)
		if isStruct {
			table(key, typeName, array)
			continue
		}
		text := ""
		if field.Doc != nil {
			text = field.Doc.Text()
		} else if field.Comment != nil {
			text = field.Comment.Text()
		}
		text = userText(field.Names[0].Name, text)
		fmt.Fprintf(b, "| `%s` | %s | %s |\n", key, typeName, strings.ReplaceAll(text, "|", "\\|"))
	}
}

func describeType(expr ast.Expr, structs map[string]*ast.StructType) (name string, array, isStruct bool) {
	switch e := expr.(type) {
	case *ast.Ident:
		if _, ok := structs[e.Name]; ok {
			return e.Name, false, true
		}
		switch e.Name {
		case "string":
			return "text", false, false
		case "int", "int64", "uint32":
			return "number", false, false
		case "bool":
			return "true or false", false, false
		case "Duration":
			return `duration ("90s", "15m", "12h", "7d")`, false, false
		}
		return e.Name, false, false
	case *ast.StarExpr:
		return describeType(e.X, structs)
	case *ast.ArrayType:
		inner, _, innerStruct := describeType(e.Elt, structs)
		if innerStruct {
			return inner, true, true
		}
		return "list of " + inner, false, false
	case *ast.MapType:
		inner, _, _ := describeType(e.Value, structs)
		return "table of " + inner, false, false
	}
	return "value", false, false
}

// userText turns a Go doc comment ("Listen is an IP:port.") into a
// description for the table ("An IP:port.").
func userText(name, comment string) string {
	text := strings.Join(strings.Fields(comment), " ")
	text = strings.TrimPrefix(text, name+", ")
	text = strings.TrimPrefix(text, name+": ")
	text = strings.TrimPrefix(text, name+" ")
	for _, verb := range []string{"is ", "are "} {
		text = strings.TrimPrefix(text, verb)
	}
	if text != "" {
		text = strings.ToUpper(text[:1]) + text[1:]
	}
	return text
}
