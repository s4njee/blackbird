# rstorrent-web

Build the Solid console and Go server into one binary. Use Node 26 with pnpm 12.21.0 and the Go toolchain pinned in `go.mod`.

```sh
pnpm -C web/ui install --frozen-lockfile
make -C web build
web/bin/rstorrent-web version
web/bin/rstorrent-web config check
web/bin/rstorrent-web serve
```

Open [the local console](http://127.0.0.1:8080) after starting the server. Its liveness probe is at `/healthz`. `make -C web dev` starts Go and Vite with hot reload at [localhost:5173](http://127.0.0.1:5173). Direct `go run ./cmd/rstorrent-web serve --dev` from `web` serves a minimal development page and enables debug logging.

On Linux the default config is `${XDG_CONFIG_HOME:-$HOME/.config}/rstorrent-web/config.toml`. Pass `--config PATH` to `serve` or `config check` to select a different file.

```toml
listen = "127.0.0.1:8080"
```

`RSTORRENT_WEB_LISTEN` takes precedence over `listen`. The scaffold accepts IPv4 and IPv6 loopback addresses.

## Daemon connection settings

```toml
[daemon]
url = "https://seedbox.example/RPC2"
protocol = "auto"
username = "rstorrent"
password_env = "SEEDBOX_RPC_PASSWORD"
```

Use either `password_env` or `password_file`. File paths are relative to the config file when given as relative paths. HTTPS uses system certificate roots by default. Set `ca_file` to add a local CA or `pin_sha256` to trust an exact leaf certificate. `RSTORRENT_WEB_DAEMON_URL` overrides the URL from the config. The default protocol probes JSON-RPC first. Set `protocol = "xml"` to force XML-RPC.

For transport development, `go test -race ./internal/rpc -run SCGI` from `web` uses the Rust testkit. Set `RSTORRENT_TESTKIT` to select its binary or `RSTORRENT_MOCK` to use a running SCGI mock. With the Docker nginx sidecar running, `go test ./internal/rpc -run HTTP -tags integration` checks its RPC connection. Set `RSTORRENT_HTTP_PORT` if the sidecar uses a port other than 18080.

## Debug RPC commands

```sh
web/bin/rstorrent-web rpc call --url scgi://127.0.0.1:15000 system.client_version
web/bin/rstorrent-web rpc list --url scgi://127.0.0.1:15000 --json
web/bin/rstorrent-web rpc stats --url scgi://127.0.0.1:15000
web/bin/rstorrent-web rpc bench --url scgi://127.0.0.1:15000 --fields 25
```

The CLI uses `[daemon]` from the config when `--url` is omitted. Supply a target as the first RPC argument where the [calling conventions](../docs/field-mapping.md#calling-conventions) require it. The JSON listing prints one torrent per line, and connection metadata goes to stderr. The 10,000-torrent benchmark uses the [Docker fixture-loading procedure](../README.md#real-rtorrent-015-in-docker).

From `web`, `go run ./cmd/fakelive --torrents 10000 --churn 2500` serves synthetic live data on port 8090. For client development, run Vite with `RSTORRENT_WEB_DEV_BACKEND=http://127.0.0.1:8090` to proxy its health and API requests there. See the [wire contract](protocol/protocol.md) for example requests and frames.

## Go engine integration tests

Load 10,000 synthetic torrents using the [Docker fixture instructions](../README.md#real-rtorrent-015-in-docker), then run this command from `web`.

```sh
RSTORRENT_ENGINE_TEST_URL=scgi://127.0.0.1:15000 \
  go test ./internal/engine -tags integration -run 'SchedulerDockerBudget|CommandDocker' -v
```

The scheduler compares two-minute windows with one and twenty simulated browsers. It reports daemon RPC busy time, CPU, and peak RSS.

For the queue and detail integration tests, set `RSTORRENT_QUEUE_TEST_URL` to a separate disposable daemon. Load two complete fixtures generated with `testkit gen --count 2 --seed 82`, then run `go test ./internal/engine -tags integration -run 'QueueDocker|SchedulerDockerStatic' -v` from `web`. The queue test changes the fixture torrents' positions and start state.
