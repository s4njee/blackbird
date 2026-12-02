# Logs and troubleshooting

## Logs

- **The server** logs to its standard error: the terminal running `blackbird serve`, `journalctl --user -u blackbird` for the systemd service, or `~/Library/Logs/blackbird.log` on macOS.
- **rtorrent** (Blackbird's own) logs to `~/.local/state/blackbird/rtorrent/rtorrent.log`. If it keeps restarting, the server log quotes its last line.
- **Each torrent** has an event log in its detail panel; the [Why? tab](../console/detail#the-why-tab) explains what's holding it back.
- **The desktop app** writes crash reports to `~/.local/state/blackbird/desktop/crash/`.

## Common problems

| Problem | What to check |
|---|---|
| rtorrent exits with "Address already in use" | Another program (often another rtorrent) uses the listening port. Choose another in `[rtorrent] port`, or stop the other one |
| "socket not found" (your own rtorrent) | rtorrent isn't running, or `network.scgi.open_local` points elsewhere. `blackbird-cli profile detect` lists the sockets it finds |
| "permission denied" on the socket | rtorrent runs as another user. Run it as yourself, or give your user access to the socket |
| "answered, but not like rtorrent" | Something else listens there, or the HTTP path is wrong (usually `/RPC2`) |
| A magnet link never starts | It has no tracker and DHT is off: turn DHT on (Settings › Connection), or add a tracker |
| Downloads are slow, the port shows closed | [Port forwarding](./port-forwarding) |
| Moving or deleting data is greyed out | No download roots: with your own rtorrent, set `download_roots` |
| Per-torrent speed limits don't apply | rtorrent only enforces them while a global limit is set |
| The queue does nothing | It's off by default (Settings › Queue), and acts only while Blackbird runs |
