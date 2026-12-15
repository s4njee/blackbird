# Backups

To move Blackbird to another machine or restore it, keep these:

| What | Where | Needed for |
|---|---|---|
| Settings | `~/.config/blackbird/config.toml` | everything |
| Users | `~/.local/share/blackbird/users.toml` | signing in |
| Server state | `~/.local/state/blackbird/state.json` | rate limits and schedules, queue settings, share limits, watch folders and import history |
| Traffic and Torrent History | `~/.local/state/blackbird/state.json.activity-*.json` | historical totals and torrent activity |
| System Log (optional) | `~/.local/state/blackbird/state.json.system-log` and `state.json.system-log.1` | recent operational history |
| AutoExtract state | `~/.local/state/blackbird/state.json.extract.json` | extraction settings and job history |
| RSS state | `~/.local/state/blackbird/state.json.rss.json` | subscriptions, processed entries and import activity (may contain private feed URLs) |
| rtorrent's session | `~/.local/state/blackbird/rtorrent/session/` | your torrents and their progress |
| rtorrent's settings | `~/.local/state/blackbird/rtorrent/settings.rc`, `custom.rc` | settings changed in the console |
| Your downloads | wherever you chose | the data itself |

Sessions (`sessions.json`) and the logs can be left out. People sign in again after a restore. Stop Blackbird before copying rtorrent's session, so it's consistent.
