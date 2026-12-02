# The mock daemon

The mock rtorrent answers rtorrent's RPC with thousands of simulated torrents, no Docker needed:

```bash
cargo run --release -p blackbird-testkit -- mock --torrents 10000 --tcp 127.0.0.1:5000
```

`--latency-ms` and `--fault-rate` simulate a slow or flaky daemon; `--frozen <unix time>` stops its clock, which the guide's screenshots use.
