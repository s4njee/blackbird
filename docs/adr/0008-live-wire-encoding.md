# ADR-0008: JSON columns with permessage-deflate

- Status: accepted (W-S3)
- Date: 2026-11-24

## Context

Clients load a slim snapshot, then receive sparse changes. W-S3 compares columnar JSON with MessagePack and uses a twofold browser decode speedup at 50,000 rows as the threshold for switching.

## Decision

Use JSON text messages and negotiate permessage-deflate. Keep column order fixed by `hello`. Use dictionaries for repeated strings and run-length arrays of changed column/value pairs.

On an AMD Ryzen 9 7900X with Go 1.27.4, Chromium 159.0.8154.6 and Firefox 159.0, the benchmark encoded matching data from `fakelive` with 500 changed rows per delta. Rates are milliseconds per operation, sizes are bytes. Go measurements are medians of 30 runs and browser measurements are medians of 12 five-operation batches. Browser timings include the UTF-8 decode step for JSON. The deflate column measures complete independent messages.

| Message | Codec | Raw bytes | Deflate bytes | Go encode ms | Chromium decode ms | Firefox decode ms |
|---|---|---:|---:|---:|---:|---:|
| 10k snapshot | JSON | 1,610,110 | 223,534 | 5.69 | 1.52 | 4.10 |
| 10k snapshot | MessagePack | 1,262,874 | 170,202 | 5.37 | 3.50 | 7.80 |
| 50k snapshot | JSON | 8,097,499 | 1,120,717 | 28.05 | 8.42 | 22.40 |
| 50k snapshot | MessagePack | 6,315,858 | 788,480 | 26.04 | 21.94 | 46.90 |
| 500-row delta | JSON | 13,518 | 3,884 | 0.132 | 0.02 | <0.10 |
| 500-row delta | MessagePack | 7,267 | 3,995 | 0.123 | 0.04 | ≤0.10 |

## Consequences

- JSON decoded 2.1–2.6 times as fast at 50,000 rows on the measured browsers. MessagePack compressed that snapshot 30% smaller. JSON compressed the typical delta to about 3.8 KiB, comfortably within WNFR-9's torrent-update budget for this workload.
- The measurements cover codec work on already available bytes. Snapshot transfer, WebSocket processing and applying values to the store are measured by the live path in later milestones.
- Rerun with `pnpm -C docs/spikes/web install --frozen-lockfile` and `node docs/spikes/web/wire.mjs` after installing the UI dependencies and Playwright Chromium and Firefox. The runner captures the same synthetic frames, asserts equivalent decoded data, and writes intermediate payloads to the local cache.

[Benchmark source](../spikes/web/wire.mjs) · [Protocol contract](../../web/protocol/protocol.md)
