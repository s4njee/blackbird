# S3 — `d.multicall2` cost

Endpoint `scgi://127.0.0.1:15000`, 7 repeats per row. Decode is the current tree-based decoder (debug/release as built).

| Request | Rows | Response | Round trip (median) | Decode (median) | Daemon CPU / call |
|---|---|---|---|---|---|
| Xml · 10 fields | 10000 | 3508.9 KiB | 55.7 ms | 16.7 ms | 48.6 ms |
| Xml · 25 fields | 10000 | 8433.5 KiB | 112.7 ms | 39.9 ms | 102.9 ms |
| Json · 10 fields | 10000 | 745.1 KiB | 45.7 ms | 2.7 ms | 47.1 ms |
| Json · 25 fields | 10000 | 2124.8 KiB | 93.5 ms | 7.6 ms | 97.1 ms |

