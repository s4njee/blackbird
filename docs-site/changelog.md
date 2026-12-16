# Changelog

What changed in each release, for people who use Blackbird. Each release's archives, checksums and rtorrent source are on its [GitHub release](https://github.com/s4njee/blackbird/releases).

## 0.0.2 (2026-12-16)

### Desktop look
- The sidebar matches XXplorer's Dark theme: its font, sizes and spacing, a grey accent, and quieter selections.
- **Settings › Appearance**: choose the accent (Blue, Purple, Pink, Red, Orange, Yellow, Green, Graphite, the system's, or your own colour) and a background tint for the dark themes (Neutral, Blue, Violet, Green, Teal, Red or Brown), which takes the backgrounds almost to black.
- The Blackbird theme draws its content as a rounded panel beside the sidebar.
- Fixes: "100.0%" no longer wraps in the Done column, and the Settings tabs fit their names.

### One download
- The AppImage carries rtorrent. On first launch the desktop app starts it and connects, with no Connect sheet; another rtorrent is under **Connect to another rtorrent…** in the **⋯** menu.
- The desktop app starts its rtorrent again after a reboot or a crash.
- Blackbird's rtorrent finds peers for magnet links without trackers: DHT is on and bootstraps from the well-known routers.
- A taken peer port (another BitTorrent client on 51413) no longer stops rtorrent: Blackbird picks a free port, keeps it, and says which. `blackbird serve` moves to 8081–8089 when 8080 is taken, unless the config file sets `listen`.
- Smaller downloads: the Linux archive is about 28 MB rather than 84, and the AppImage 23 MB rather than 61, without debug information or (in the AppImage) the CLI.

## 0.0.1 (2026-12-15)

The first release with everything in one download.

### Installing
- One download per system (Linux x86_64 and aarch64, macOS arm64 and x86_64) with rtorrent included, a container image and a desktop AppImage. From source, `make check` and `make` build everything, rtorrent too.
- `blackbird init` sets up the downloads folder, the port and the first user; `blackbird service install` starts Blackbird when you log in.
- Blackbird runs its own rtorrent: it starts it, restarts it if it stops, keeps its settings, and stops it cleanly. Your own rtorrent still works with `[daemon] url`. The desktop app finds it, or starts it when the web console isn't installed.

### Renamed
- rstorrent is now Blackbird: `blackbird` (the server, was `rstorrent-web`), `blackbird-desktop` (was `rstorrent`) and `blackbird-cli`. Settings, sign-ins and saved passwords carry over; old environment variables still work with a warning. Prometheus metrics are named `blackbird_*`.

### Web console
- Share limits by torrent, label or globally; rtorrent's seeding ratio; moving finished downloads; an incomplete folder; watched folders.
- The Why? tab explains what's holding a torrent back, with the fix.
- Download finished files from the browser; the status bar shows whether the port is open.
- Sonarr, Radarr and other tools can use Blackbird as a qBittorrent download client.

### Licence
- Blackbird is MIT-licensed. The bundled rtorrent stays GPL-2.0-or-later; every release offers its complete source.
