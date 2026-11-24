# S2 — finding active torrents

Custom view filter: `or={d.up.rate=,d.down.rate=,d.hashing=}`. Endpoint `unix://./docker/rtorrent-0.15/run/socket/rpc.socket`, 7 repeats, protocol Xml unless noted.

| Request | Rows | Response | Round trip (median) | Decode (median) | Daemon CPU / call |
|---|---|---|---|---|---|
| `main` | 10000 | 3508.9 KiB | 96.1 ms | 30.5 ms | 94.3 ms |
| `started` | 7031 | 2502.8 KiB | 59.8 ms | 21.1 ms | 64.3 ms |
| `leeching` | 3496 | 1222.4 KiB | 33.1 ms | 10.2 ms | 32.9 ms |
| `seeding` | 3535 | 1280.5 KiB | 34.5 ms | 12.2 ms | 30.0 ms |
| `hashing` | 1 | 0.5 KiB | 0.1 ms | 0.0 ms | 0.0 ms |
| `active` | 5546 | 1996.7 KiB | 56.7 ms | 16.7 ms | 50.0 ms |
| `view.filter_all rstorrent_active` + fetch | 1 | 0.6 KiB | 33.7 ms | 0.0 ms | 41.4 ms |
| `view.filter_all` alone | 0 | 0.1 KiB | 34.9 ms | 0.0 ms | 30.0 ms |

