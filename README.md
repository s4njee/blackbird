# Blackbird

Blackbird is a client for [rtorrent](https://github.com/rakshasa/rtorrent) 0.15, built to stay fast with tens of thousands of torrents. It has three parts:

- **The web console** (`blackbird`): a Go server with a SolidJS interface that runs next to rtorrent and works from any browser. Live torrent list with filters, labels, tags and saved views; a detail panel (General, Files, Peers, Trackers, Transfer, Pieces, Why?); adding by file, magnet or URL; moving and downloading data; statistics; users and sessions. Automation runs in the server: share limits, move on complete, an incomplete folder, watched folders and a download queue. Sonarr, Radarr and other tools can use it as a qBittorrent download client. See the [web server guide](web/README.md).
- **The desktop app** (`blackbird-desktop`): a native app written in Rust with [GPUI](https://www.gpui.rs) and the mkit component kit. It connects to rtorrent directly (first-run dialog, profiles, keyring) and has the same live table, filters, detail pane, limits, queue and notifications.
- **The CLI** (`blackbird-cli`): a headless client for scripts and debugging.

**User guide:** [s4njee.github.io/blackbird](https://s4njee.github.io/blackbird/), built from [docs-site/](docs-site/) and published to GitHub Pages from `main`.

**Status:** the web console and desktop app are in daily use; [plan.md](plan.md) tracks the work. Milestone M23 is making installation one build with rtorrent included, and M24 a user guide published on GitHub Pages. The finished desktop v1 plan is in [docs/plans/desktop-v1.md](docs/plans/desktop-v1.md).

## Install

Blackbird is built from source for now; release archives come with plan M23. One `make` builds everything, rtorrent included, into `dist/`:

```bash
git clone https://github.com/s4njee/blackbird && cd blackbird && make check
```

```bash
make && make install PREFIX=~/.local
```

`make check` lists any missing toolchains and libraries with your platform's install command: Rust (pinned in `rust-toolchain.toml`), Go, Node 22.13+ with pnpm, a C++ compiler, and the libcurl, OpenSSL, zlib and ncurses development files for rtorrent (plus xkbcommon, Wayland, X11 and fontconfig for the desktop app on Linux). `make server`, `make desktop` and `make rtorrent` build one part; `make uninstall PREFIX=…` removes the programs and leaves config, state and downloads alone.

**Web console.** Start it with `blackbird serve`, open the address it prints, and follow the one-time setup link to create the first user. The [web server guide](web/README.md) covers its configuration.

**Desktop app on Arch Linux.** `packaging/aur/blackbird` (release) and `packaging/aur/blackbird-git` hold the PKGBUILDs. Until they're on the AUR, build from a checkout:

```bash
cd packaging/aur/blackbird-git && makepkg -si
```

**Desktop app on any Linux.** `packaging/appimage/build.sh` makes an AppImage (needs `appimagetool`). Or build and install into `~/.local`:

```bash
cargo build --release -p blackbird-app -p blackbird-cli && packaging/linux/install.sh ~/.local target/release
```

The desktop app needs Vulkan, Wayland or X11, xkbcommon and fontconfig at runtime. Installing its `.desktop` file registers Blackbird for `magnet:` links and `.torrent` files.

**Upgrading from rstorrent.** The programs were called `rstorrent`, `rstorrent-cli` and `rstorrent-web`. On first start Blackbird copies their settings to its own folders (`~/.config/blackbird`, `~/.local/share/blackbird`, `~/.local/state/blackbird`; the desktop app's under `blackbird/desktop`), reads the old `RSTORRENT_*` environment variables with a warning, keeps signed-in browsers signed in, and copies saved passwords from the `rstorrent` keyring entries. The old folders are left in place. Prometheus metrics are now named `blackbird_*`.

## Connecting to rtorrent

Blackbird needs rtorrent **0.15.x** with its XML-RPC/JSON-RPC interface open. The desktop app's first launch asks how to reach it and tries the usual socket paths for you.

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

Blackbird is released under the [MIT License](LICENSE). [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) lists the licences of the libraries and fonts built into it; `scripts/third_party_notices.py` regenerates it. rtorrent, which Blackbird talks to (and will bundle as a separate program, plan M23), is GPL-2.0-or-later.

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

The first run opens the connection dialog. `BLACKBIRD_CONFIG` and `BLACKBIRD_STATE` point at alternative config and state files. `BLACKBIRD_FRAME_STATS=1` prints frame-time percentiles, and `BLACKBIRD_AUTOSCROLL=3` scrolls continuously as a benchmark. Tab and Shift+Tab move between the toolbar, search, sidebar, table and detail tabs; Enter or Space activates the focused control.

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
