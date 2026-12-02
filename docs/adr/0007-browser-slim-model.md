# ADR-0007: Full slim model in the browser

- Status: accepted (W-S2)
- Date: 2026-11-24

## Context

W-S2 compares an object-per-row Solid store with typed columns and a version signal per row. The prototype renders 44 recycled DOM rows, each with 13 columns and a 30 px height. It scrolls continuously and applies 2,500 rate changes once per second.

## Decision

Keep the full slim model in each browser. Store numeric columns in typed arrays, keep string dictionaries and a hash-to-slot map, and invalidate each row with one version signal. Reuse an indexed view for filter and sort results. Keep viewport-only server views as the fallback if the production app exceeds its budgets.

The following Playwright run used Solid 2.0.3, Chromium 159.0.8154.6, and Firefox 159.0 on a Linux AMD Ryzen 9 7900X. Frame work includes updating the pool and forced layout. The separate rAF measurements include the display refresh wait. Filter and sort were timed together through two animation frames. Chromium memory includes live JS heap and backing storage after GC. Firefox reports the content process's explicit JS allocations and includes engine overhead.

| Browser | Rows | Layout | Frame work p95 / p99 ms | rAF p95 / p99 ms | Delta apply p95 ms | Filter + sort to paint ms | JS MiB |
|---|---:|---|---:|---:|---:|---:|---:|
| Chromium | 10,000 | Row objects | 3.7 / 8.4 | 16.80 / 16.80 | 15.2 | 27.4 | 9.2 |
| Chromium | 10,000 | Typed columns | 2.8 / 3.7 | 16.80 / 16.80 | 1.8 | 31.1 | 6.4 |
| Chromium | 50,000 | Row objects | 3.0 / 9.1 | 16.70 / 16.80 | 19.7 | 41.3 | 24.8 |
| Chromium | 50,000 | Typed columns | 2.9 / 3.7 | 16.80 / 16.80 | 1.4 | 31.3 | 19.3 |
| Firefox | 10,000 | Row objects | 6.0 / 16.0 | 17.08 / 17.32 | 19.0 | 20.0 | 83.8 |
| Firefox | 10,000 | Typed columns | 6.0 / 6.0 | 17.08 / 17.10 | 3.0 | 30.0 | 29.8 |
| Firefox | 50,000 | Row objects | 5.0 / 17.0 | 17.08 / 17.26 | 34.0 | 51.0 | 112.8 |
| Firefox | 50,000 | Typed columns | 5.0 / 5.0 | 17.08 / 17.16 | 2.0 | 29.0 | 54.2 |

## Consequences

- Typed columns met the 16 ms frame-work budget, and 50k delta application stayed at or below 2 ms p95 in both browsers. Both the 10k and 50k filter/sort and heap results stayed under WNFR-4 and WNFR-6. Chromium reported no long tasks and the maximum measured frame work for typed columns in Firefox was 9 ms.
- The headless rAF intervals reflect a roughly 60 Hz refresh interval. The production WNFR-3 gate belongs to E23.1 and uses the completed app on the reference laptop. It will include painting and report long tasks separately from refresh cadence.
- After installing the UI dependencies and Playwright Chromium and Firefox, run `node docs/spikes/web/browser.mjs 10000 50000` on Linux. The runner writes Playwright traces and Firefox memory reports under the local cache. Set `BLACKBIRD_SPIKE_OUTPUT` to select another directory.

[Benchmark runner](../spikes/web/browser.mjs) · [Firefox memory reporting](https://firefox-source-docs.mozilla.org/performance/memory/dmd.html#trigger)
