# S3 — `d.multicall2` cost

Endpoint `unix://./docker/rtorrent-0.15/run/socket/rpc.socket`, 7 repeats per row. Decode is the current tree-based decoder (debug/release as built).

| Request | Rows | Response | Round trip (median) | Decode (median) | Daemon CPU / call |
|---|---|---|---|---|---|
| Xml · 10 fields | 10000 | 3508.9 KiB | 55.4 ms | 17.2 ms | 65.7 ms |
| Xml · 25 fields | 10000 | 8433.5 KiB | 115.8 ms | 39.7 ms | 110.0 ms |
| Json · 10 fields | 10000 | 745.1 KiB | 45.1 ms | 2.8 ms | 45.7 ms |
| Json · 25 fields | 10000 | 2124.8 KiB | 91.5 ms | 7.3 ms | 91.4 ms |

