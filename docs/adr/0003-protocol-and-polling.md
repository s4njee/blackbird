# ADR-0003: Protocol choice and polling tiers

- Status: accepted (M0, from spikes S2 and S3)
- Date: 2026-10-31

## Context

rtorrent has no push notifications and handles RPC on its single main thread. S3 measured daemon cost at about 1.8 µs per torrent plus about 0.35 µs per field per torrent for `d.multicall2`, the same for XML-RPC and JSON-RPC. On the client side, JSON-RPC is 4.6× smaller and decodes about 6× faster. S2 showed that a custom view filtered by `view.filter_all` finds active torrents for about 2.1–3.5 µs per torrent, and that the built-in `active` view isn't usable.

## Decision

1. **Protocol.** Probe for JSON-RPC (`system.client_version` with `Content-Type: application/json`) and use it when present. Otherwise use XML-RPC. Always send `load.raw*` over XML-RPC, because JSON can't carry binary data.
2. **T1 (active).** On connect, create the custom view `rstorrent_active` with filter `or={d.up.rate=,d.down.rate=,d.hashing=}`. Each tick sends one `system.multicall` (XML) or batch (JSON) of `view.filter_all rstorrent_active` + `d.multicall2 "" rstorrent_active <slim fields>`. The interval is 1 s up to 5k torrents and 2 s above that.
3. **T2 (all, slim).** ≤ 10 fields, every 5 s below 5k torrents and 10 s at 10k, scaling linearly above that.
4. **T3 (static/wide).** Only for new hashes, plus a 10-minute refresh.
5. Budget: daemon RPC CPU ≤ 10% of wall time (NFR-7). Expected at 10k: about 1–2% (T1) + about 0.5% (T2) + T0/detail.

## Consequences

- The client creates one view on the daemon. It isn't persistent and disappears when rtorrent restarts, so it is re-created on reconnect.
- If another tool also uses a view named `rstorrent_active`, it will be overwritten. The name is namespaced to make this unlikely.

## Amendment (M2)

- **T2 carries 15 columns, not ≤ 10.** The custom `rstorrent.queued`/`rstorrent.paused` tags and `d.up.total` (for ratio) ride along. At 10k torrents that's about 70 ms of daemon time every 10 s, still under 1%.
- **T4 is one call** (spike F10). Flattened per-tracker columns give swarm sizes and tracker failure counts for every torrent in about 40 ms, every 60 s.
- **Only transport errors end a session.** Faults and decode errors in a poll are logged once per tier and the round continues. If the daemon rejects the custom view, T1 is skipped and the Full tier keeps rates current.
- **Measured** with `blackbird-cli watch` against 10,050 real torrents: RPC busy 2.3% average (4.7% peak) in steady state.

## Go engine (M12)

- A single scheduler polls up to 200 visible rows and each distinct focused torrent and tab. With no browsers, it polls Global and T1 every 5 seconds and T2 every 30 seconds.
- T3 uses a filtered `d.multicall.filtered` for a small set of new hashes. Bulk additions, a full refresh, and daemons without the filtered method use `d.multicall2`.
- Mutations use XML `system.multicall` in batches of at most 500 calls. Polling continues to use the negotiated protocol.
- Reconnect publishes a stale snapshot until T2 and T3 both succeed. The combined delta preserves surviving row IDs and the store epoch.
