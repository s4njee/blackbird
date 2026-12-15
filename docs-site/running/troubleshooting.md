# Logs and troubleshooting

Start with [Diagnostics](../console/diagnostics.md) for installation checks or the [System Log](../console/system-log.md) to trace a connection or automation failure without opening a terminal.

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
| rtorrent stopped a torrent "without saying why" | Usually a full disk or missing permissions on its folder. rtorrent's log has the details |
| A finished torrent sits in the incomplete folder | Its log says why the move failed (often a file of that name already in the destination); use **Move data** |

## What the Why? tab tells you

Select a torrent and open **Why?**: it lists what's holding the torrent back, most important first, with the fix as a button.

| Answer | Means | Fix |
|---|---|---|
| Checking | rtorrent is verifying the data | Wait |
| Files are missing or damaged | The data on disk doesn't match the torrent | **Force recheck**, or put the files back |
| Out of disk space | rtorrent closed it, or the disk is nearly full | Free space or **Move data**, then start it |
| rtorrent reports an error | rtorrent's message, quoted | Depends on the message; **Start** retries |
| Stopped because of a share limit | A [share limit](../automation/share-limits) was reached | Raise the limit, or start it to keep seeding |
| Waiting in the queue | Its position and how many may download at once | **Force start** |
| Stopped without saying why | rtorrent paused it itself, usually a storage problem | Check rtorrent's log, then **Start** |
| Every file is set to Skip | Nothing to download | Choose files in the **Files** tab |
| Waiting for metadata | A magnet link fetching the torrent's details | Wait for peers, or turn on DHT |
| Every tracker is failing | Peers can only come from DHT and peer exchange | Check the **Trackers** tab |
| No peers, or no seeds | Nobody with the data is connected; it shows what the trackers report | Wait, check [port forwarding](./port-forwarding), or find another source |
| A speed limit caps it | The global or alternative limit is in use | Settings › Bandwidth |
| Stalled | Peers are connected but nothing arrives | Wait; check port forwarding |

## Questions

**Can I use Blackbird with rtorrent on another machine?** Yes: set `[daemon] url` to its HTTPS front end or SCGI port ([Using your own rtorrent](../guide/existing-rtorrent)). Moving and deleting data need `download_roots` as that machine sees them.

**Does rtorrent keep running when Blackbird stops?** Blackbird's own rtorrent stops with it and starts with it again, keeping its torrents. Your own rtorrent keeps running; rules that live in rtorrent (seeding ratio, move on complete) still work, while share limits and the queue wait for Blackbird.

**Can the desktop app and the web console run at the same time?** Yes, on the same rtorrent. They share labels, tags, limits and the queue's order; only one enforces the queue at a time.

**Is it safe to expose the console to the internet?** Only behind TLS ([TLS](../integrations/tls)) with good passwords; prefer a VPN. Never expose rtorrent's own RPC.

**Where are my settings?** See the table in [Backups](./backups).
