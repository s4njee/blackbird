package main

import (
	"bytes"
	"context"
	"fmt"
	"strings"
	"testing"

	"blackbird/web/internal/docsref"
)

// TestCLIReference renders docs-site/reference/cli.md from each command's
// own --help (plan E37.3).
func TestCLIReference(t *testing.T) {
	commands := []struct {
		args  []string
		about string
	}{
		{[]string{"init"}, "Writes a first `config.toml` and the first user, asking for what the flags don't give when run in a terminal."},
		{[]string{"serve"}, "Runs the web console, and the rtorrent Blackbird manages unless `[daemon] url` points at your own."},
		{[]string{"config", "check"}, "Checks a config file and explains each mistake or risky setting."},
		{[]string{"service", "install"}, "Makes Blackbird start at login: a systemd user unit on Linux, a launchd agent on macOS. `service uninstall` takes the same flags."},
		{[]string{"user", "add"}, "Adds a user (`user add NAME`). `user passwd NAME`, `user remove NAME` and `user list` take the same flags."},
		{[]string{"rpc"}, "Talks to rtorrent directly, for debugging."},
		{[]string{"rpc", "call"}, "Calls one rtorrent method; `list`, `stats` and `bench` take the same flags."},
	}
	var b strings.Builder
	b.WriteString("# The blackbird command\n\n`blackbird` is the web server and the tool that sets it up. With no arguments it prints:\n\n```text\n")
	b.WriteString(usage)
	b.WriteString("```\n\n`blackbird version` prints the version.\n")
	for _, c := range commands {
		var out, errs bytes.Buffer
		_ = run(context.Background(), append(append([]string{}, c.args...), "-h"), &out, &errs)
		help := strings.TrimRight(out.String()+errs.String(), "\n")
		if help == "" {
			t.Errorf("%v prints no help", c.args)
		}
		fmt.Fprintf(&b, "\n## blackbird %s\n\n%s\n\n```text\n%s\n```\n", strings.Join(c.args, " "), c.about, help)
	}
	docsref.Check(t, "cli.md", b.String())
}
