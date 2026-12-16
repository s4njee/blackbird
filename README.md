<p align="center">
  <img src="packaging/linux/icons/blackbird-256.png" alt="Blackbird" width="128" height="128">
</p>

<h1 align="center">Blackbird</h1>

<p align="center">
  A fast BitTorrent client for Linux and macOS, built on <a href="https://github.com/rakshasa/rtorrent">rtorrent</a>.<br>
  One download, rtorrent included: a native desktop app, a web console, and a CLI.
</p>

<p align="center">
  <a href="https://github.com/s4njee/blackbird/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/s4njee/blackbird?sort=semver&display_name=tag"></a>
  <a href="https://github.com/s4njee/blackbird/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/s4njee/blackbird/actions/workflows/ci.yml/badge.svg?branch=main"></a>
  <a href="https://github.com/s4njee/blackbird/actions/workflows/release.yml"><img alt="Release build" src="https://github.com/s4njee/blackbird/actions/workflows/release.yml/badge.svg"></a>
  <a href="https://s4njee.github.io/blackbird/"><img alt="User guide" src="https://github.com/s4njee/blackbird/actions/workflows/docs.yml/badge.svg?branch=main&label=guide"></a>
  <a href="LICENSE"><img alt="MIT licence" src="https://img.shields.io/github/license/s4njee/blackbird"></a>
  <img alt="Linux and macOS" src="https://img.shields.io/badge/platform-Linux%20%7C%20macOS-555">
  <img alt="rtorrent 0.15.7" src="https://img.shields.io/badge/rtorrent-0.15.7-555">
  <a href="https://github.com/s4njee/blackbird/pkgs/container/blackbird"><img alt="Container image" src="https://img.shields.io/badge/ghcr.io-s4njee%2Fblackbird-555?logo=docker&logoColor=white"></a>
</p>

<p align="center">
  <a href="https://github.com/s4njee/blackbird/releases/latest"><b>Download</b></a> ·
  <a href="https://s4njee.github.io/blackbird/">User guide</a> ·
  <a href="docs-site/changelog.md">Changelog</a>
</p>

![The Blackbird desktop app in its dark theme with the red tint: servers, status and label filters in the sidebar, the torrent list with live rates, and a torrent's details on the right](docs-site/public/shots/desktop.png)

## Download

Get the file for your system from the [latest release](https://github.com/s4njee/blackbird/releases/latest). Each one carries its own rtorrent; nothing else needs installing.

| Your system | Download | Then |
|---|---|---|
| **Linux desktop** (x86_64, aarch64) | `Blackbird-<version>-x86_64.AppImage` (or `-aarch64`) | `chmod +x` it and open it. Blackbird starts its own rtorrent, saving to `~/Downloads`. Needs glibc 2.36+ (Debian 12, Ubuntu 23.04, Fedora 37 or newer). |
| **macOS** (Apple silicon, Intel) | `blackbird-<version>-macos-arm64.tar.gz` (or `-x86_64`) | Drag `Blackbird.app` to Applications. It isn't notarized yet: open it the first time with **Open** from the Finder's context menu. |
| **A server, NAS or seedbox** | `blackbird-<version>-linux-x86_64.tar.gz` (or `-aarch64`) | The web console: run `bin/blackbird serve` and open the setup link it prints. |
| **Containers** | `ghcr.io/s4njee/blackbird:latest` | `docker run … ghcr.io/s4njee/blackbird` runs the web console and its rtorrent ([how](https://s4njee.github.io/blackbird/guide/install#in-a-container)). |

Check a download against `SHA256SUMS` from the same release (`sha256sum -c SHA256SUMS --ignore-missing`). The [install guide](https://s4njee.github.io/blackbird/guide/install) has the details, and the [first run](https://s4njee.github.io/blackbird/guide/first-run) page what to do next. Windows isn't supported: rtorrent doesn't run there.

## What's in it

- **The desktop app** (`blackbird-desktop`): a native app in Rust with [GPUI](https://www.gpui.rs). A live torrent table that stays smooth with tens of thousands of torrents, filters by status, label and tracker, a detail inspector (files, peers, trackers, pieces, speed charts), speed limits and a schedule, a download queue, watched folders, RSS, notifications and a tray icon. It opens `magnet:` links and `.torrent` files, runs its own rtorrent, and also connects to rtorrent on another machine (SSH, TCP, Unix socket or HTTPS, with passwords in the system keyring).
- **The web console** (`blackbird`): a Go server with a SolidJS interface for any browser. The same live list with saved views and tags, a detail panel with a "Why?" tab that explains a stuck torrent, adding by file, magnet or URL, moving and downloading data, statistics, and users and sessions. Automation runs in the server, browser closed: share limits, move on complete, an incomplete folder, watched folders and the queue. Sonarr, Radarr and other tools can use it as a qBittorrent download client. It manages its own rtorrent and restarts it if it stops.
- **The CLI** (`blackbird-cli`): a headless client for scripts and debugging.
- **rtorrent 0.15.7**, built static, as a separate program next to them.

**Status:** [v0.0.2](https://github.com/s4njee/blackbird/releases/tag/v0.0.2) (2026-12-16) is the latest release: one download for the desktop, with rtorrent included. Both apps are in daily use; [plan.md](plan.md) tracks the work and [backlog-prod.md](backlog-prod.md) the road to a one-download client that needs no terminal.

## Building from source

One `make` builds everything, rtorrent included, into `dist/`:

```bash
git clone https://github.com/s4njee/blackbird && cd blackbird && make check
```

```bash
make && make install PREFIX=~/.local
```

`make check` lists any missing toolchains and libraries with your platform's install command: Rust (pinned in `rust-toolchain.toml`), Go, Node 22.13+ with pnpm, a C++ compiler, and the libcurl, OpenSSL, zlib and ncurses development files for rtorrent (plus xkbcommon, Wayland, X11 and fontconfig for the desktop app on Linux). `make server`, `make desktop` and `make rtorrent` build one part; `make uninstall PREFIX=…` removes the programs and leaves config, state and downloads alone.

**Arch Linux.** `packaging/aur/blackbird` (release) and `packaging/aur/blackbird-git` hold the PKGBUILDs. Until they're on the AUR, build from a checkout: `cd packaging/aur/blackbird-git && makepkg -si`.

**An AppImage.** `packaging/appimage/build.sh` makes one (needs `appimagetool`). The desktop app needs Vulkan, Wayland or X11, xkbcommon and fontconfig at runtime. Installing its `.desktop` file registers Blackbird for `magnet:` links and `.torrent` files.

**Upgrading from rstorrent.** The programs were called `rstorrent`, `rstorrent-cli` and `rstorrent-web`. On first start Blackbird copies their settings to its own folders (`~/.config/blackbird`, `~/.local/share/blackbird`, `~/.local/state/blackbird`; the desktop app's under `blackbird/desktop`), reads the old `RSTORRENT_*` environment variables with a warning, keeps signed-in browsers signed in, and copies saved passwords from the `rstorrent` keyring entries. The old folders are left in place. Prometheus metrics are now named `blackbird_*`.

## Connecting to an rtorrent of your own

Blackbird runs its own rtorrent unless you point it at another one: an existing rtorrent on this machine, or one on a seedbox. It needs rtorrent **0.15.x** with its XML-RPC/JSON-RPC interface open. In the desktop app, use **Connect to another rtorrent…**; it tries the usual socket paths for you.

**Local socket (recommended).** In `~/.rtorrent.rc`:

```
network.scgi.open_local = (cat,(session.path),rpc.socket)
```

Then connect to `unix:///home/you/.local/share/rtorrent/session/rpc.socket` (or wherever `session.path` points). The socket must be readable and writable by your user and nobody else: rtorrent's RPC can run commands. [docs/rtorrent.service](docs/rtorrent.service) is a systemd user unit that starts rtorrent with a private umask. No rtorrent installed? `docker/rtorrent-daemon` runs 0.15.7 in Docker with this exact layout (socket in `~/.local/share/rtorrent`, downloads in `~/Downloads/rtorrent`, port 51413, DHT and PeX on): `cd docker/rtorrent-daemon && env UID=$(id -u) GID=$(id -g) docker compose up -d --wait`, then `blackbird-cli profile add local unix://$HOME/.local/share/rtorrent/rpc.socket --local --default`.

**TCP.** `network.scgi.open_port = 127.0.0.1:5000` and connect to `scgi://127.0.0.1:5000`. Only bind to localhost: SCGI has no authentication.

**HTTP(S), for remote daemons.** Put a web server in front of the socket (nginx `scgi_pass`), with basic auth and TLS, and connect to `https://host/RPC2`. The password is kept in the OS keyring, and a self-signed certificate can be pinned by its fingerprint in the connection dialog. Set `download_roots` on such a profile to allow deleting or moving data on that machine (see below).

## Troubleshooting

- **"socket not found"**: rtorrent isn't running, or `network.scgi.open_local` points somewhere else. `blackbird-cli profile detect` lists the sockets it can find.
- **"permission denied"**: the socket belongs to another user (rtorrent running as a service user). Run rtorrent as yourself, or add yourself to its group and give the socket group access.
- **"answered, but not like rtorrent"**: something else is listening there (an SSH or web server), or the HTTP path is wrong (it's usually `/RPC2`).
- **"stopped mid-response"**: the daemon restarted or is overloaded; Blackbird reconnects on its own. With tens of thousands of torrents, raise the polling intervals in Settings → Polling.
- **The queue does nothing**: it's off by default (Settings → Queue), and it only acts while Blackbird is running.
- **Per-torrent limits don't apply**: rtorrent only enforces them while a global limit is set.
- **A crash**: the report is in `~/.local/state/blackbird/desktop/crash/`, and the next launch says so.

## License

Blackbird is released under the [MIT License](LICENSE). [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) lists the licences of the libraries and fonts built into it; `scripts/third_party_notices.py` regenerates it. rtorrent, which Blackbird bundles as a separate program, is GPL-2.0-or-later; each release carries its source (`rtorrent-source-<version>.tar.gz`).

## Workspace

| Folder | What it is |
|---|---|
| `crates/rtorrent-rpc` | Transports (SCGI over Unix socket/TCP, HTTP(S) with auth and certificate pinning), XML-RPC and JSON-RPC codecs, streaming row decoders, typed commands. No GUI. |
| `crates/blackbird-core` | Profiles and keyring, the torrent store, status derivation, and the polling engine (tiers, commands, history, event log, reconnect). No GUI. |
| `crates/blackbird-app` | The GPUI desktop app (`blackbird-desktop` binary): theme, window shell, torrent table, connection dialog. |
| `crates/blackbird-cli` | `blackbird-cli`, a headless debug client. |
| `crates/blackbird-testkit` | Mock rtorrent daemon, fixture generator/loader, Docker harness, spike tooling. |
| `web/` | The web server (`blackbird`, Go) and the console (`web/ui`, SolidJS), built into one binary; see [web/README.md](web/README.md). |

Design decisions are in [docs/adr](docs/adr). Spike results are in [docs/spikes](docs/spikes/README.md). The rtorrent field mapping is in [docs/field-mapping.md](docs/field-mapping.md).

The [web server guide](web/README.md) covers running, configuring and developing it.

## Developing

Rust 1.98 (pinned in `rust-toolchain.toml`). On Linux the app needs Wayland/X11, xkbcommon, Vulkan and fontconfig development packages.

```bash
cargo test --workspace
```

### Real rtorrent 0.15 in Docker

The integration suite starts rtorrent 0.15.7 (built from upstream tags), runs against it over the Unix socket, TCP and HTTP, and tears it down:

```bash
cargo test -p blackbird-testkit --features integration --test integration
```

To keep a daemon running for manual work, start it with `docker compose up -d --wait` in `docker/rtorrent-0.15` (set `UID`/`GID` to your own). Then:

```bash
cargo run --release -p blackbird-testkit -- gen --count 10000 --out docker/rtorrent-0.15/run/downloads/fixtures
```

```bash
cargo run --release -p blackbird-testkit -- load --url unix://$PWD/docker/rtorrent-0.15/run/socket/rpc.socket --manifest docker/rtorrent-0.15/run/downloads/fixtures/manifest.json
```

```bash
cargo run --release -p blackbird-cli -- --url unix://$PWD/docker/rtorrent-0.15/run/socket/rpc.socket version
```

**Re-recording the `rtorrent-rpc` fixtures** (needed whenever a field enum gains a field; `tests/recorded.rs` checks every field against them). The tests expect a fresh daemon with 50 fixtures under `/downloads/rec` and a second tracker on the first started multi-file torrent:

```bash
U=unix://$PWD/docker/rtorrent-0.15/run/socket/rpc.socket
cargo run --release -p blackbird-testkit -- gen --count 50 --out docker/rtorrent-0.15/run/downloads/rec
cargo run --release -p blackbird-testkit -- load --url $U --manifest docker/rtorrent-0.15/run/downloads/rec/manifest.json --data-root /downloads/rec/data
# pick the first started multi-file torrent in `main`, then:
cargo run --release -p blackbird-cli -- --url $U call d.tracker.insert <HASH> 1 udp://second.invalid:1337/announce
cargo run --release -p blackbird-testkit -- record --url $U
```

Note that the integration suite tears the compose stack down (and deletes its session) when it finishes.

### Desktop app

```bash
cargo run --release -p blackbird-app
```

The first run starts Blackbird's own rtorrent (built by `make rtorrent`, or found on `PATH`). `BLACKBIRD_CONFIG` and `BLACKBIRD_STATE` point at alternative config and state files. `BLACKBIRD_FRAME_STATS=1` prints frame-time percentiles, and `BLACKBIRD_AUTOSCROLL=3` scrolls continuously as a benchmark. Tab and Shift+Tab move between the toolbar, search, sidebar, table and detail tabs; Enter or Space activates the focused control.

Only one instance runs per user. Launching `blackbird-desktop <magnet or .torrent path>` again hands the links to the running window over `$XDG_RUNTIME_DIR/blackbird.sock` (override with `BLACKBIRD_SOCKET`; `BLACKBIRD_MULTI_INSTANCE=1` turns this off). `packaging/linux/blackbird.desktop` registers the app for `magnet:` links and `.torrent` files. Removing with data on a remote profile, and moving data there, only touch paths under the profile's `download_roots`:

```toml
[[profile]]
name = "seedbox"
url = "https://seedbox.example:8443/RPC2"
download_roots = ["/srv/torrents"]
```

### Queue

Enable **Download queue** in **Settings → Queue** and set **Max active downloads**. Ordinary adds and starts beyond the cap wait until a slot opens. **Force start** bypasses the limit. Desktop and web share queue order on the daemon, and only one connected Blackbird process schedules it at a time. The web server can run the queue without a browser open. An optional [rTorrent queue script](docs/rtorrent-queue.rc) can advance existing queued downloads with Blackbird stopped, but should not enforce the queue alongside Blackbird. See the [download queue guide](docs-site/automation/queue.md).

On web and desktop, [Watch Folders and AutoTools](docs-site/automation/watched-folders.md) import torrents and route nested drops automatically. The [transfer scheduler](docs-site/automation/transfer-scheduler.md) assigns one mode to a range of hours across selected weekdays.

`BLACKBIRD_DEMO_COMMAND=<row command>` (for example `remove-data` or `move`) runs a row menu command on the first row once loaded; `app:settings:<section>`, `app:global-limits`, `app:alt` and `app:panic` (to check crash reports) work too. It's for screenshots and manual checks.

### CLI

```bash
cargo run --release -p blackbird-cli -- profile add desktop unix:///run/rtorrent/rpc.socket --local --default
```

```bash
cargo run --release -p blackbird-cli -- list --sort down --reverse --limit 20
```

Also available: `watch` (run the polling engine and report client CPU and daemon load), `version`, `stats`, `add <file|magnet|url> [--dir] [--label] [--paused]`, `call <method> [args…]`, `bench`, and `profile list|add|remove|test|detect`. Pass `--json` for machine-readable output. For HTTP profiles, `profile add … --user U --password-stdin` stores the password in the OS keyring.

### Mock daemon

No Docker needed. This serves 10,000 simulated torrents on `scgi://127.0.0.1:5000`:

```bash
cargo run --release -p blackbird-testkit -- mock --torrents 10000
```

### Performance

```bash
cargo bench -p blackbird-core -p blackbird-app --bench scale --bench table && scripts/bench_check.py
```

`scripts/bench_check.py` fails if any benchmark is more than 15% slower than `benches/baseline.json` (`--update` records a new baseline; record it on the machine class that checks it). `scripts/ui_perf.sh [seconds]` runs the app against 10k mock torrents, scrolling and re-sorting, and checks NFR-2; `scripts/soak.sh [seconds]` watches memory for growth (24 h by default). Both need a display. Results per release are in [docs/perf](docs/perf).

### Fuzzing

The decoders have cargo-fuzz targets (nightly toolchain):

```bash
cd crates/rtorrent-rpc/fuzz && cargo +nightly fuzz run -O rows -- -max_total_time=600
```

Targets: `xmlrpc`, `rows`, `jsonrpc`, `scgi`, `http`.

### Spikes

```bash
cargo run --release -p blackbird-app --example table_spike
```

`blackbird-testkit audit|views|bench --url …` reproduces S1–S3.
