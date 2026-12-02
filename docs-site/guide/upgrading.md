# Upgrading

Install the new version over the old one (`make && make install`, or a new release archive) and restart Blackbird. An upgrade keeps everything:

| What | Where |
|---|---|
| Settings | `~/.config/blackbird/config.toml` |
| Users | `~/.local/share/blackbird/users.toml` |
| Signed-in sessions, server state | `~/.local/state/blackbird/` |
| rtorrent's config, session and log | `~/.local/state/blackbird/rtorrent/` |
| The desktop app's profiles and state | `~/.config/blackbird/desktop/`, `~/.local/state/blackbird/desktop/` |
| Your downloads | wherever you chose (`~/Downloads`) |

`XDG_CONFIG_HOME`, `XDG_DATA_HOME` and `XDG_STATE_HOME` move these folders. On macOS the config folder is `~/Library/Application Support/blackbird`.

A newer rtorrent that comes with Blackbird picks up the same session: your torrents and their progress stay.

## From rstorrent

Blackbird used to be called rstorrent (`rstorrent`, `rstorrent-cli`, `rstorrent-web`). The first time a Blackbird program starts, it:

- copies the old settings folders (`rstorrent`, `rstorrent-web`) to the new ones, leaving the old ones in place;
- reads the old `RSTORRENT_*` environment variables, with a warning to rename them (`RSTORRENT_WEB_LISTEN` is now `BLACKBIRD_LISTEN`);
- keeps signed-in browsers signed in;
- copies saved passwords from the `rstorrent` keyring entries.

Prometheus metrics are now named `blackbird_*`, so dashboards need the new names.

## Uninstalling

`make uninstall PREFIX=…` removes the programs and nothing else. To remove everything, also delete the folders above, except your downloads.
