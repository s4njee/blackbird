# What Blackbird is

Blackbird is a client for [rtorrent](https://github.com/rakshasa/rtorrent) 0.15, the fast, low-memory BitTorrent engine. rtorrent does the downloading; Blackbird gives you a way to see and steer it, built to stay quick with tens of thousands of torrents.

It comes in three parts:

- **The web console** (`blackbird`). A server that runs on the machine with your torrents and serves a console to any browser: the live torrent list with filters, labels, tags and saved views; a detail panel that explains why a torrent is stuck; adding by file, magnet or URL; moving and downloading data; statistics; users and sessions. Automation runs here too: share limits, moving finished downloads, an incomplete folder, watched folders and a download queue. Sonarr, Radarr and other tools can use it as a qBittorrent download client.
- **The desktop app** (`blackbird-desktop`). A native app for Linux and macOS that connects to rtorrent directly, with the same live table, filters, detail pane, limits and queue, plus notifications and a tray icon.
- **The CLI** (`blackbird-cli`). A command-line client for scripts and for checking a connection.

## Who runs rtorrent

By default **Blackbird runs its own rtorrent**: `blackbird serve` starts the rtorrent that comes with it, restarts it if it stops, and shuts it down cleanly with the server. You never configure rtorrent by hand; its settings are in the console. The desktop app connects to the same rtorrent, or starts it itself when you don't use the web console.

If you already run rtorrent, perhaps on another machine or as a service, Blackbird uses that one instead: see [Using your own rtorrent](./existing-rtorrent).

## What it doesn't do

Blackbird isn't a torrent search engine or an indexer, and it doesn't hide your traffic: use a VPN if you need one. It only works with rtorrent, not with other BitTorrent clients.

Next: [install it](./install).
