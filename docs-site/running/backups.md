# Backups

To move Blackbird to another machine or restore it, keep these:

| What | Where | Needed for |
|---|---|---|
| Settings | `~/.config/blackbird/config.toml` | everything |
| Users | `~/.local/share/blackbird/users.toml` | signing in |
| Server state | `~/.local/state/blackbird/state.json` | alternative limits and schedule, queue settings, share limits, watched folders |
| rtorrent's session | `~/.local/state/blackbird/rtorrent/session/` | your torrents and their progress |
| rtorrent's settings | `~/.local/state/blackbird/rtorrent/settings.rc`, `custom.rc` | settings changed in the console |
| Your downloads | wherever you chose | the data itself |

Sessions (`sessions.json`) and the event log can be left out: people sign in again. Stop Blackbird before copying rtorrent's session, so it's consistent.
