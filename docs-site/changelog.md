# Changelog

What changed in each release, for people who use Blackbird. Each release's archives, checksums and rtorrent source are on its [GitHub release](https://github.com/s4njee/blackbird/releases).

## Unreleased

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
