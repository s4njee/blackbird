# System Log

Open **Settings → System Log** on web or desktop. This is the installation-wide view for connection changes, command and audit activity, and unattended jobs. The selected torrent’s **Log** and **Why?** views remain available separately.

- Filter by source, severity, time range, or keyword. A torrent hash or an extraction job ID also works as a search term.
- **Follow new entries** refreshes the view automatically. Turn it off to inspect a snapshot. Refreshing, searching, or leaving the page does not clear the journal.
- **Blackbird** entries come from the application. **rTorrent RPC** entries are messages surfaced through the daemon connection. When Blackbird recognizes a managed local daemon, **rTorrent host log** shows a bounded tail of its stdout and stderr. The approximate-time symbol means the original line had no timestamp. For external daemons, Blackbird shows RPC events but cannot read the remote host log.
- The Blackbird journal retains up to 2,000 recent entries across two rotating files, each at most 2 MiB. Managed rTorrent’s own log has separate retention. Web operators need an administrator account.

Use **Download redacted log** on the web or **Copy redacted log** on desktop when sharing a report. These include timestamps, severities, sources, and safe summaries for up to 500 matching entries. They omit raw messages, hostnames, user names, paths, torrent hashes, and job IDs. For troubleshooting access and configuration, see [Diagnostics](diagnostics.md).
