package settings

import (
	"errors"
	"fmt"
	"path/filepath"
	"strings"

	"blackbird/web/internal/rpc"
)

// Move on complete (plan E26.1, docs/spec/automation.md): rtorrent itself
// moves a finished torrent's data, so it happens without any client. The
// rule is a set of daemon methods; their bodies never change at runtime
// (rtorrent can't redefine a method), so the template lives in variables
// and the method names carry a version.

// MoveVersion names this revision of the rule's methods.
const MoveVersion = "v1"

// MoveHandler is the key of the rule's handlers on rtorrent's events.
const MoveHandler = "rstorrent_move"

// moveRule names one installation of the rule; tests use their own.
type moveRule struct{ version, handler string }

var defaultMove = moveRule{MoveVersion, MoveHandler}

func (r moveRule) name(s string) string { return "rstorrent.move." + r.version + "." + s }

// Daemon variables holding the template: prefix + label + suffix when label
// is 1, else prefix alone. An empty prefix means no template.
var (
	MovePrefixVar = defaultMove.name("prefix")
	MoveSuffixVar = defaultMove.name("suffix")
	MoveLabelVar  = defaultMove.name("label")
)

// moveScript moves the data into the target folder without overwriting
// anything; rtorrent passes the target and the data path as $1 and $2.
const moveScript = `set -e; target=$1; source=$2; case "$target" in /*) ;; *) echo "$target is not an absolute path" >&2; exit 1;; esac; mkdir -p "$target"; dest="$target/$(basename "$source")"; test "$source" = "$dest" && exit 0; if test -e "$dest"; then echo "$dest already exists" >&2; exit 1; fi; mv "$source" "$dest"`

// rcQuote quotes a string for rtorrent's command parser.
func rcQuote(s string) string {
	return `"` + strings.NewReplacer(`\`, `\\`, `"`, `\"`).Replace(s) + `"`
}

// MoveMethod is one daemon method of the rule.
type MoveMethod struct {
	Name, Body string
}

// MoveMethods are the rule's methods, in install order.
func MoveMethods() []MoveMethod { return defaultMove.methods() }

func (r moveRule) methods() []MoveMethod {
	n := r.name
	return []MoveMethod{
		// The folder to move to: the torrent's own rstorrent.move_to, else the template.
		{n("target"), fmt.Sprintf(`if=(d.custom,rstorrent.move_to),(d.custom,rstorrent.move_to),(if,(%[1]s),(if,(%[3]s),(cat,(%[1]s),(d.custom1),(%[2]s)),(%[1]s)),(cat,))`, n("prefix"), n("suffix"), n("label"))},
		// The data's path: a multi-file torrent's directory is its folder.
		{n("path"), `if=(d.is_multi_file),(d.directory),(cat,(d.directory),/,(d.name))`},
		{n("relocated"), `d.directory.set=$d.custom=rstorrent.move_dir ;d.custom.set=rstorrent.moved,$d.custom=rstorrent.move_dir ;d.custom.set=rstorrent.move_error, ;d.custom.set=rstorrent.move_to, ;d.save_full_session=`},
		// A failed move clears move_to too, or the restart's hash check would try again forever.
		{n("failed"), `d.custom.set=rstorrent.move_error,$d.custom=rstorrent.move_dir ;d.custom.set=rstorrent.move_to, ;d.save_full_session=`},
		{n("relocate"), fmt.Sprintf(`d.stop= ;d.close= ;branch=((execute.nothrow,sh,-c,%s,rstorrent-move,(d.custom,rstorrent.move_dir),(%s))),((%s)),((%s))`,
			rcQuote(moveScript), n("path"), n("failed"), n("relocated"))},
		{n("restart"), n("relocate") + `= ;d.start=`},
		{n("go"), fmt.Sprintf(`branch=((d.state)),((%s)),((%s))`, n("restart"), n("relocate"))},
		// The entry point: only complete torrents with a target move.
		{n("run"), fmt.Sprintf(`d.custom.set=rstorrent.move_dir,$%s= ;branch=((if,(d.complete),(d.custom,rstorrent.move_dir))),((%s))`, n("target"), n("go"))},
	}
}

// MoveHandlers are the rule's event handlers: every finished download, and
// a hash check of a torrent that has its own move_to (one complete when
// added, E31.3).
func MoveHandlers() [][2]string { return defaultMove.handlers() }

func (r moveRule) handlers() [][2]string {
	run := r.name("run")
	return [][2]string{
		{"event.download.finished", run + "="},
		{"event.download.hash_done", fmt.Sprintf("branch=((d.custom,rstorrent.move_to)),((%s))", run)},
	}
}

// MoveInstall are the calls that install the rule. method.insert faults
// for names that already exist; callers ignore those.
func MoveInstall() []rpc.Call { return defaultMove.install() }

func (r moveRule) install() []rpc.Call {
	calls := []rpc.Call{
		{Method: "method.insert", Params: []any{"", r.name("prefix"), "string", ""}},
		{Method: "method.insert", Params: []any{"", r.name("suffix"), "string", ""}},
		{Method: "method.insert", Params: []any{"", r.name("label"), "value", int64(0)}},
	}
	for _, m := range r.methods() {
		calls = append(calls, rpc.Call{Method: "method.insert", Params: []any{"", m.Name, "simple", m.Body}})
	}
	for _, h := range r.handlers() {
		calls = append(calls, rpc.Call{Method: "method.set_key", Params: []any{"", h[0], r.handler, h[1]}})
	}
	return calls
}

// SplitMoveTemplate checks a template such as /downloads/completed/{label}
// and splits it around {label}. An empty template is allowed: no moves.
func SplitMoveTemplate(template string) (prefix, suffix string, label bool, err error) {
	if template == "" {
		return "", "", false, nil
	}
	if strings.Count(template, "{label}") > 1 {
		return "", "", false, errors.New("use {label} at most once")
	}
	prefix, suffix, label = strings.Cut(template, "{label}")
	path := strings.ReplaceAll(template, "{label}", "label")
	if !filepath.IsAbs(path) || filepath.Clean(path) != path || strings.ContainsAny(path, "{}\x00\r\n") {
		return "", "", false, errors.New("expected a clean absolute path, optionally containing {label}")
	}
	return prefix, suffix, label, nil
}

// MoveTemplateOf joins the variables back into the template.
func MoveTemplateOf(prefix, suffix string, label bool) string {
	if prefix == "" {
		return ""
	}
	if label {
		return prefix + "{label}" + suffix
	}
	return prefix
}

// MoveTemplateSet are the calls that set the template (after MoveInstall).
func MoveTemplateSet(template string) ([]rpc.Call, error) {
	prefix, suffix, label, err := SplitMoveTemplate(template)
	if err != nil {
		return nil, err
	}
	flag := int64(0)
	if label {
		flag = 1
	}
	return []rpc.Call{
		{Method: MovePrefixVar + ".set", Params: []any{"", prefix}},
		{Method: MoveSuffixVar + ".set", Params: []any{"", suffix}},
		{Method: MoveLabelVar + ".set", Params: []any{"", flag}},
	}, nil
}

// MoveTemplateRead are the calls that read the template back; a fault
// means the rule isn't installed (no template).
func MoveTemplateRead() []rpc.Call {
	return []rpc.Call{{Method: MovePrefixVar, Params: []any{""}}, {Method: MoveSuffixVar, Params: []any{""}}, {Method: MoveLabelVar, Params: []any{""}}}
}

// MoveRC renders the rule and template as .rtorrent.rc lines, so it
// survives a daemon restart without a client.
func MoveRC(template string) string { return defaultMove.rc(template) }

func (r moveRule) rc(template string) string {
	prefix, suffix, label, err := SplitMoveTemplate(template)
	if err != nil || prefix == "" {
		return ""
	}
	flag := 0
	if label {
		flag = 1
	}
	lines := []string{
		fmt.Sprintf("method.insert = %s, string, %s", r.name("prefix"), rcQuote(prefix)),
		fmt.Sprintf("method.insert = %s, string, %s", r.name("suffix"), rcQuote(suffix)),
		fmt.Sprintf("method.insert = %s, value, %d", r.name("label"), flag),
	}
	for _, m := range r.methods() {
		lines = append(lines, fmt.Sprintf("method.insert = %s, simple, %s", m.Name, rcQuote(m.Body)))
	}
	for _, h := range r.handlers() {
		lines = append(lines, fmt.Sprintf("method.set_key = %s, %s, %s", h[0], r.handler, rcQuote(h[1])))
	}
	return strings.Join(lines, "\n") + "\n"
}
