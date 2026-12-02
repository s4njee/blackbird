package daemon

import (
	"os"
	"strings"
	"testing"

	"blackbird/web/internal/docsref"
	"blackbird/web/internal/settings"
)

// TestRtorrentReference renders docs-site/reference/rtorrent.md: the config
// Blackbird writes for its own rtorrent, and the lines someone running their
// own rtorrent adds (plan E37.3).
func TestRtorrentReference(t *testing.T) {
	managed := Config{Dir: "~/.local/state/blackbird/rtorrent", Downloads: "~/Downloads", Port: 51413, DHT: true, PEX: true}
	queue, err := os.ReadFile("../../../docs/rtorrent-queue.rc")
	if err != nil {
		t.Fatal(err)
	}
	var b strings.Builder
	b.WriteString(`# rtorrent configuration

## The rtorrent Blackbird runs

Unless ` + "`[daemon] url`" + ` points at your own rtorrent, ` + "`blackbird serve`" + ` runs one and writes its config at every start, from ` + "`[rtorrent]`" + ` in ` + "`config.toml`" + `. With the defaults it is:

` + "```ini\n" + managed.RC() + "```\n" + `
` + "`settings.rc`" + ` holds what you change in **Settings**, saved every five minutes and when Blackbird stops. Put anything else in ` + "`custom.rc`" + ` in the same folder; Blackbird never writes it, and it is read last, so it wins.

## Running your own rtorrent

Blackbird works with rtorrent 0.15 started any way you like. It needs an RPC socket it can reach. The simplest is a Unix socket only your user can open, in ` + "`~/.rtorrent.rc`" + `:

` + "```ini\nnetwork.scgi.open_local = (cat,(session.path),rpc.socket)\n```\n" + `
Then set ` + "`[daemon] url = \"unix:///path/to/session/rpc.socket\"`" + `. rtorrent's RPC can run commands on your machine, so never expose it without authentication: for another machine, put a web server with TLS and a password in front (` + "`https://host/RPC2`" + `).

### Move finished downloads

Settings › Directories › **Move completed to** installs these methods in the running rtorrent, so rtorrent moves each finished download itself, even when Blackbird isn't running. Add them to your rc file to keep them across restarts (the console's Advanced settings shows the lines for your current settings). For a target of ` + "`/downloads/done/{label}`" + `:

` + "```ini\n" + settings.MoveRC("/downloads/done/{label}") + "```\n" + `
### The download queue without Blackbird

rtorrent has no queue of its own. Blackbird keeps one; with these lines rtorrent starts waiting torrents in queue order even when Blackbird isn't running:

` + "```ini\n" + string(queue) + "```\n")
	docsref.Check(t, "rtorrent.md", b.String())
}
