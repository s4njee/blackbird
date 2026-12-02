# Blackbird web server

Build the Solid console and Go server into one binary. Use Node 26 with pnpm 12.21.0 and the Go toolchain pinned in `go.mod`.

```sh
pnpm -C web/ui install --frozen-lockfile
make -C web build
web/bin/blackbird version
web/bin/blackbird config check
web/bin/blackbird serve
```

Open [the local console](http://127.0.0.1:8080) after starting the server. Its liveness probe is at `/healthz`. `make -C web dev` starts Go and Vite with hot reload at [localhost:5173](http://127.0.0.1:5173). Direct `go run ./cmd/blackbird serve --dev` from `web` serves a minimal development page and enables debug logging.

On Linux the default config is `${XDG_CONFIG_HOME:-$HOME/.config}/blackbird/config.toml`. Pass `--config PATH` to `serve` or `config check` to select a different file.

```toml
listen = "127.0.0.1:8080"          # IP:port; ":8080" or "0.0.0.0:8080" for every interface
base_path = "/rtorrent"            # serve below a prefix behind a reverse proxy; default "/"
trusted_proxies = ["10.0.0.0/8"]   # reverse proxies (CIDRs or IPs) allowed to forward client details

[tls]                              # serve HTTPS directly; set both or neither
cert = "cert.pem"
key = "key.pem"

[auth]
users_file = "users.toml"          # default ${XDG_DATA_HOME:-~/.local/share}/blackbird/users.toml
sessions_file = "sessions.json"    # default ${XDG_STATE_HOME:-~/.local/state}/blackbird/sessions.json
session_idle = "7d"                # durations: "90s", "15m", "12h", "7d"
session_max = "30d"
trusted_header = "Remote-User"     # user name from an authenticating proxy; needs trusted_proxies

download_roots = ["/mnt/data/downloads"]   # where the server may move or delete torrent data
trash_dir = "/mnt/data/.trash"     # optional: deleted data goes here instead
session_dir = "/var/lib/rtorrent/session"  # optional: where this server sees rtorrent's session folder, for .torrent comments in the General tab (default: rtorrent's own session.path)
state_file = "state.json"          # alt limits, schedule, queue; default ${XDG_STATE_HOME:-~/.local/state}/blackbird/state.json

[[volumes]]                        # filesystems shown on the stats page
path = "/mnt/data"
name = "data"

[fetch]
allow_private = false              # let .torrent URL downloads reach private and loopback addresses

[live]
max_browsers = 100                 # open /api/live connections in total
max_browsers_per_user = 20

[polling]                          # override polling intervals; omit a key to keep its default
full = "20s"                       # also: visible, active, static, swarm, global, detail,
                                   #       idle_active, idle_full, idle_global (minimum 250ms)

[qbittorrent]                      # a qBittorrent-compatible API at /api/v2 for Sonarr, Radarr and others (docs/spec/qbittorrent-api.md)
enabled = false

[port_check]                       # whether rtorrent's port is reachable (docs/port-forwarding.md)
interval = "5m"                    # how often incoming peers are sampled
window = "1h"                      # an hour of activity without one counts as probably closed
external_url = ""                  # optional, off by default: asks a third party, e.g. "https://checker.example/?port={port}"
```

`BLACKBIRD_LISTEN` and `BLACKBIRD_BASE_PATH` take precedence over `listen` and `base_path`. Relative file paths resolve next to the config file. `download_roots` must be existing absolute directories other than `/`; with the managed rtorrent and no `download_roots`, the downloads folder is the root. `config check` explains each error and prints warnings, for example when the server accepts plain HTTP from other machines.

## Signing in

The console always asks for a user name and password, except with `serve --no-auth`, which only works on loopback addresses. On first start with no users, the server logs a one-time setup link that creates the first account. Or create accounts from the command line:

```sh
web/bin/blackbird user add admin            # prompts for the password twice
printf '%s\n' "$PASSWORD" | web/bin/blackbird user add admin --password-stdin
web/bin/blackbird user passwd admin
web/bin/blackbird user remove admin
web/bin/blackbird user list
```

Removing a user or changing a password ends that user's sessions at once, even while the server runs. Sessions survive restarts and end after `session_idle` without use or `session_max` after sign-in. Repeated failed sign-ins from one address or for one user are slowed down, up to five minutes per attempt.

Behind a proxy that authenticates users itself, set `trusted_proxies` and `auth.trusted_header` (for example `Remote-User`); the header is ignored from any other address. Scripts sign in with `POST /api/v1/session`, keep the cookie, and send the returned `csrfToken` in `X-CSRF-Token` on every change. See [ADR-0010](../docs/adr/0010-web-security-model.md) for the details.

Every response carries a strict Content Security Policy (same-origin only, no inline script or style), `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`, and `frame-ancestors 'none'`. Console markup must use classes rather than literal `style=""` attributes. HTTPS responses also carry HSTS.

## Settings and statistics

Open **Settings** from the top bar to edit connection, bandwidth, queue and download defaults. The form shows the underlying configuration key and reports each result after saving. General includes password and session controls. Advanced shows the current values, polling overrides and a copyable `.rtorrent.rc` snippet.

Open **Statistics** from the status bar for live transfer totals, the last hour of throughput, disk pressure and space by label. Hover over the chart or focus it and use the arrow keys to inspect a sample. Move-on-complete saves a destination draft. The shared daemon rule is tracked in E26.1, and queue ownership is tracked in E26.3.

## rtorrent

By default Blackbird runs its own rtorrent ([ADR-0014](../docs/adr/0014-managed-rtorrent.md)): `serve` starts the one bundled next to it (`../libexec/blackbird/rtorrent`, which `make` and the release archives include, else `rtorrent` on `PATH`), restarts it if it exits, and stops it cleanly with the server. Its config, session, socket and log are in `${XDG_STATE_HOME:-~/.local/state}/blackbird/rtorrent/`, readable only by you. Settings changed in the console are saved to `settings.rc` there and restored at the next start; put your own rtorrent lines in `custom.rc` next to it, which is imported last.

```toml
[rtorrent]
downloads = "~/Downloads"          # where torrents download to; also the download root when download_roots is empty
port = 51413                       # listening port for peers and DHT; forward it on your router (docs/port-forwarding.md)
dht = true                         # find peers without trackers
pex = true
binary = ""                        # another rtorrent 0.15 to run
managed = true                     # false: don't run one (set [daemon] url instead)
```

`downloads` and `port` apply when rtorrent starts with no saved settings; after that, change them in Settings. If rtorrent keeps exiting, the server log says why (for example "Address already in use" when another rtorrent has the port).

To use an rtorrent you run yourself, set `[daemon] url`; Blackbird then doesn't start one.

## Connecting to your own rtorrent

```toml
[daemon]
url = "https://seedbox.example/RPC2"
protocol = "auto"
username = "blackbird"
password_env = "SEEDBOX_RPC_PASSWORD"
```

Use either `password_env` or `password_file`. File paths are relative to the config file when given as relative paths. HTTPS uses system certificate roots by default. Set `ca_file` to add a local CA or `pin_sha256` to trust an exact leaf certificate. `BLACKBIRD_DAEMON_URL` overrides the URL from the config. The default protocol probes JSON-RPC first. Set `protocol = "xml"` to force XML-RPC.

For transport development, `go test -race ./internal/rpc -run SCGI` from `web` uses the Rust testkit. Set `BLACKBIRD_TESTKIT` to select its binary or `BLACKBIRD_MOCK` to use a running SCGI mock. With the Docker nginx sidecar running, `go test ./internal/rpc -run HTTP -tags integration` checks its RPC connection. Set `BLACKBIRD_HTTP_PORT` if the sidecar uses a port other than 18080.

## Debug RPC commands

```sh
web/bin/blackbird rpc call --url scgi://127.0.0.1:15000 system.client_version
web/bin/blackbird rpc list --url scgi://127.0.0.1:15000 --json
web/bin/blackbird rpc stats --url scgi://127.0.0.1:15000
web/bin/blackbird rpc bench --url scgi://127.0.0.1:15000 --fields 25
```

The CLI uses `[daemon]` from the config when `--url` is omitted. Supply a target as the first RPC argument where the [calling conventions](../docs/field-mapping.md#calling-conventions) require it. The JSON listing prints one torrent per line, and connection metadata goes to stderr. The 10,000-torrent benchmark uses the [Docker fixture-loading procedure](../README.md#real-rtorrent-015-in-docker).

From `web`, `go run ./cmd/fakelive --torrents 10000 --churn 2500` serves synthetic live data on port 8090. For client development, run Vite with `BLACKBIRD_DEV_BACKEND=http://127.0.0.1:8090` to proxy its health and API requests there. See the [wire contract](protocol/protocol.md) for example requests and frames.

## Live updates and load testing

Browsers follow the daemon over the WebSocket at `/api/live` (see the [wire contract](protocol/protocol.md)). The server polls rtorrent once, however many browsers are open, and sends each browser at most one delta and one global frame per second. `[live] max_browsers` (default 100) and `max_browsers_per_user` (default 20) cap connections.

`cmd/loadgen` measures many browsers at once. With the mock daemon and a server whose `[daemon] url` points at it:

```sh
cargo run --release -p blackbird-testkit -- mock --torrents 10000 --tcp 127.0.0.1:15500
BLACKBIRD_LOADGEN_PASSWORD=... go run ./cmd/loadgen --url http://127.0.0.1:8080 --user admin \
  --clients 20 --duration 60s --pid "$(pgrep -f 'blackbird serve')"
```

It prints per-browser wire traffic, frames per second by type, sequence gaps, and the server's CPU and peak resident memory.

## Browser tests

`pnpm -C web/ui e2e` builds the console (with the component gallery at `/dev/gallery`), starts the Rust mock daemon with 300 torrents and a fresh server, and runs the Playwright specs in Chromium. Build the mock first with `cargo build --release -p blackbird-testkit`. Screenshot baselines live in `web/ui/e2e/screens.spec.ts-snapshots`; refresh them with `--update-snapshots` after an intended visual change. The scrolling and sorting check runs in Chromium and Firefox at a larger size:

```sh
BLACKBIRD_E2E_TORRENTS=10000 pnpm -C web/ui e2e --grep perf-scroll
```

`pnpm -C web/ui bench` times the live store's delta and snapshot handling.

## Health and metrics

`/healthz` answers `ok` while the process runs. `/readyz` answers `ready` while rtorrent is connected, and 503 with the reason otherwise. `/metrics` is in Prometheus text format: torrents, RPC busy time and ratio, polling intervals and back-off, RPC time and polls per tier, connection state and reconnects, live browsers, frames, bytes, dropped deltas and snapshots, and process CPU and memory. It answers scrapers on this machine without signing in; requests relayed by a proxy or from other machines must be signed in.

## Go engine integration tests

Load 10,000 synthetic torrents using the [Docker fixture instructions](../README.md#real-rtorrent-015-in-docker), then run this command from `web`.

```sh
BLACKBIRD_ENGINE_TEST_URL=scgi://127.0.0.1:15000 \
  go test ./internal/engine -tags integration -run 'SchedulerDockerBudget|CommandDocker' -v
```

The scheduler compares two-minute windows with one and twenty simulated browsers. It reports daemon RPC busy time, CPU, and peak RSS.

The move-on-complete rule (E26.1) has its own Docker test, which writes torrents and data into the harness's downloads folder and removes them afterwards: `go test ./internal/settings -tags integration -run MoveRuleDocker -v` from `web` (set `BLACKBIRD_SCGI_URL` and `BLACKBIRD_DOWNLOADS` for another daemon). The incomplete folder (E31.3) runs end to end through the server the same way: `go test ./internal/api -tags integration -run IncompleteFolderDocker -v`.

For the queue and detail integration tests, set `BLACKBIRD_QUEUE_TEST_URL` to a separate disposable daemon. Load two complete fixtures generated with `testkit gen --count 2 --seed 82`, then run `go test ./internal/engine -tags integration -run 'QueueDocker|SchedulerDockerStatic' -v` from `web`. The queue test changes the fixture torrents' positions and start state.
