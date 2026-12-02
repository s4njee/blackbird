# M0 spikes: results and decisions

All numbers come from rtorrent 0.15.7 in the test container (`docker/rtorrent-0.15`), loaded with 10,000 fixture torrents (`blackbird-testkit gen --count 10000 --seed 1`). Measured on 2026-10-31 on an AMD Ryzen 9 7900X (Linux, Wayland, 144 Hz display) with release builds. The raw reports are next to this file. Re-run any of them with:

```bash
cargo run --release -p blackbird-testkit -- audit --url unix://$PWD/docker/rtorrent-0.15/run/socket/rpc.socket
```

(`views` and `bench` take the same `--url`.)

## S1: field audit ([raw](s1-field-audit.md))

**Result: every method in plan §3.5 exists in 0.15.7, with the expected type.** 807 methods are listed. This includes `d.load_date`, `d.free_diskspace`, `d.chunks_seen`, `d.throttle_name.set`, `p.banned.set`, `p.disconnect` and `d.skip.total`.

Findings that change the plan:

| # | Finding | Consequence |
|---|---|---|
| F1 | `throttle.global_*.max_rate(.set)` is in **bytes/s**. | No unit conversion. Use the plain setter. |
| F2 | `d.free_diskspace` works over RPC. | Free space on a remote daemon is solved (plan risk removed). |
| F3 | `d.bitfield` is upper-case hex, 1 bit per chunk, MSB first. `d.chunks_seen` is 2 hex digits per chunk. | Piece map and availability decoders (E7.2) parse hex. |
| F4 | JSON-RPC rejects non-UTF-8 bodies (`-32700` parse error). | `load.raw*` (binary `.torrent` data) must always go over XML-RPC, even on a JSON-RPC connection. |
| F5 | A **closed** (stopped) torrent reports `d.complete=0` and `d.completed_bytes=0` even when its data is complete. | "Completed" for stopped torrents can't come from `d.complete`. Use `d.timestamp.finished > 0`, plus the last value seen while open (E2.3). |
| F6 | A storage error at start (e.g. permission denied) is **silent over RPC**. `d.message` stays empty, and the torrent reads `state=1, is_open=1, is_active=0`. All 98 `d.*` getters match a paused torrent apart from completion. The reason is only in rtorrent's log. (After a later `d.check_hash` it drops to `is_open=0`.) | The client can't tell "failed to start" from "paused" by polling. E2.3 must decide on a mitigation, e.g. rstorrent tags its own pauses (`d.custom=rstorrent.paused`) and flags untagged inactive torrents as "Stopped unexpectedly", or E9 tails the daemon log. |
| F7 | Commands passed to `load.*` need rtorrent quoting for values with spaces (`d.custom1.set="Linux ISOs"`). Otherwise: "Command on torrent creation failed: Junk at end of input", recorded in `d.message`. | The command builder (E1.5) must quote every value. |
| F8 | Without fast-resume data, rtorrent queues a quick hash check for every started torrent with data and works through them one at a time. 10k imports take hours to settle. | Fixtures embed `libtorrent_resume`. The Add dialog's "skip hash check" (E6.1) can use the same mechanism. |
| F9 | Fault codes differ by protocol. XML: `-506` unknown method, `-500` bad params / unknown hash. JSON: `-32601`, `-32602`, `-32000`. | Error mapping in core must not depend on numeric codes. The mock reproduces both. |
| F10 | (Found in M1.) `d.multicall2` can flatten per-tracker data into one string column: `cat="$t.multicall=,t.url=,cat=|"` gives `url1|url2|`, and `cat="$t.multicall=,t.is_enabled=,cat=:,t.scrape_complete=,cat=:,t.scrape_incomplete=,cat=|"` gives `1:12:3|0:0:0|`. Each took about 35–42 ms end to end for all 10k torrents. The plain `t.multicall=,t.url=` form returns nested arrays. | Tracker hosts (for the sidebar) and swarm seeds/peers (tier T4) come from one `d.multicall2` over all torrents, not rolling per-torrent `t.multicall` batches. |

## S2: finding active torrents ([raw](s2-views.md))

The question: can tier T1 (active torrents, every second) avoid fetching all 10k rows?

- The built-in **`active` view isn't "has traffic"**. rtorrent adds a download when it resumes, and only the ncurses UI removes it. It held 5,546 of 10k (started, not paused, including failed starts). Not usable for T1.
- A **custom view works**: `view.add rstorrent_active` with `view.filter rstorrent_active "or={d.up.rate=,d.down.rate=,d.hashing=}"`, refreshed with `view.filter_all` and fetched in the same `system.multicall`. Over RPC the filter must use `cmd=` syntax. The rc-file form `((cmd))` is accepted but evaluates false for every download.
- **Cost.** `view.filter_all` evaluates the filter for every download: about **2.1–3.5 µs per torrent** of daemon CPU (21–35 ms at 10k across three runs. The raw file is the noisiest run). Fetching 10 fields for all torrents costs about **5.3 µs per torrent** (about 53 ms at 10k). The event-maintained built-in views (`leeching`, `seeding`, `started`) cost only their membership.

**Decision (ADR-0003).** T1 uses the `rstorrent_active` custom view, refreshed and fetched in one round trip. It runs every 1 s up to 5k torrents and every 2 s above that, which is about 1–2% daemon CPU at 10k. T2 (all torrents, slim) defaults to every 10 s at 10k, about 0.5%. Together with T0 (visible rows) this is well inside NFR-7 (≤ 10%).

## S3: `d.multicall2` cost ([unix](s3-multicall-unix.md), [tcp](s3-multicall-tcp.md))

10k torrents, median of 7 runs:

| Protocol | Fields | Response | Round trip | Client decode (tree decoder) | Daemon CPU |
|---|---|---|---|---|---|
| XML-RPC | 10 | 3.4 MiB | 55 ms | 17 ms | 49–66 ms |
| XML-RPC | 25 | 8.2 MiB | 113–116 ms | 40 ms | 103–110 ms |
| JSON-RPC | 10 | 0.7 MiB | 45 ms | 2.8 ms | 46–47 ms |
| JSON-RPC | 25 | 2.1 MiB | 92–94 ms | 7.3 ms | 91–97 ms |

- **Daemon time dominates the round trip and scales with rows × fields** (about 0.35 µs per field per torrent, plus about 1.8 µs per torrent). Socket vs TCP makes no measurable difference locally.
- **JSON-RPC is 4.6× smaller on the wire and decodes about 6× faster than XML-RPC** with today's tree decoder. The XML path must get the streaming decoder planned in E1.3 (target ≤ 150 ms for 10k × 25 fields, already met at 40 ms even with the tree decoder).
- The cold start at 10k (one 25-field fetch) is about 100 ms over the socket. NFR-1 (≤ 2 s XML, ≤ 1 s JSON) has large headroom.

**Decision (ADR-0003).** Prefer JSON-RPC when available. Keep T2 at ≤ 10 fields and fetch wide/static fields only in T3.

## S4: GPUI table (`crates/blackbird-app/examples/table_spike.rs`)

A 13-column `uniform_list` matching the design (26 px rows, progress bars, zebra striping) with cached `SharedString` cells. It scrolls automatically while 10% of rows change every second. The frame interval is the time between successive renders, so it includes vsync (6.94 ms at 144 Hz).

| Scenario | Frame interval p50 / p95 / p99 | Row build p99 |
|---|---|---|
| 10k rows, static, scrolling 3 rows/frame | 6.95 / 7.61 / 7.91 ms | 0.46 ms |
| 10k rows, 1 Hz updates, not scrolling | 6.95 / 7.43 / 7.96 ms | 0.46 ms |
| 10k rows, 1 Hz updates, scrolling 0.25 rows/frame | 6.95 / 7.40 / 7.92 ms | 0.46 ms |
| 10k rows, 1 Hz updates, scrolling 3 rows/frame (about 430 rows/s) | 7.06 / 20.85 / 22.13 ms | 1.50 ms |
| 50k rows, 1 Hz updates, scrolling 3 rows/frame | 7.12 / 14.08 / 20.61 ms | 0.93 ms |

- **Cost is per-viewport.** 50k rows behaves like 10k.
- **NFR-2 is met** at realistic scroll speeds with live updates: p99 under 8 ms, every frame at 144 Hz.
- The only frame drops come from text shaping freshly formatted strings during an extreme fling under heavy churn. Mitigations for E4.1: quantize displayed rates so strings repeat, keep numeric columns monotabular, and avoid reformatting unchanged cells (the store already caches display strings per field).

**Decision.** Build the torrent table on GPUI `uniform_list` directly, as planned. mkit's `virtual-list`/`data-table` will be evaluated in M3 for header, resize and selection behavior, and must not add per-row overhead.
