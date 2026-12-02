# The Docker harness

`docker/rtorrent-0.15` runs rtorrent 0.15.7, built by the same script as the bundled one, for integration tests: a Unix socket, SCGI over TCP (`127.0.0.1:15000`) and HTTP with a password (`127.0.0.1:18080`).

```bash
docker compose -f docker/rtorrent-0.15/compose.yaml up -d --wait
cargo test -p blackbird-testkit --features integration --test integration
cd web && go test -tags integration ./...
```
