# S1 — rtorrent field audit

Probed `unix://./docker/rtorrent-0.15/run/socket/rpc.socket` against rtorrent 0.15.7 with 10000 torrents loaded. 807 methods listed by `system.listMethods`.

## Download fields (`d.*`)

| Method | Exists | Type | Sample |
|---|---|---|---|
| `d.hash` | yes | string | "19788AA6DA612360069C7A9AAA4A9BB05BFF2515" |
| `d.name` | yes | string | "Internet Archive scan 1967 - part 0" |
| `d.size_bytes` | yes | int | 26468 |
| `d.completed_bytes` | yes | int | 26468 |
| `d.left_bytes` | yes | int | 0 |
| `d.down.rate` | yes | int | 0 |
| `d.up.rate` | yes | int | 0 |
| `d.down.total` | yes | int | 0 |
| `d.up.total` | yes | int | 0 |
| `d.ratio` | yes | int | 0 |
| `d.state` | yes | int | 1 |
| `d.is_open` | yes | int | 1 |
| `d.is_active` | yes | int | 1 |
| `d.complete` | yes | int | 1 |
| `d.is_hash_checking` | yes | int | 0 |
| `d.hashing` | yes | int | 0 |
| `d.message` | yes | string | "" |
| `d.peers_complete` | yes | int | 0 |
| `d.peers_accounted` | yes | int | 0 |
| `d.peers_connected` | yes | int | 0 |
| `d.peers_not_connected` | yes | int | 0 |
| `d.custom1` | yes | string | "Archives" |
| `d.load_date` | yes | int | 1793497403 |
| `d.creation_date` | yes | int | 1700000000 |
| `d.directory` | yes | string | "/downloads/fixtures/data/Archives" |
| `d.directory_base` | yes | string | "/downloads/fixtures/data/Archives" |
| `d.base_path` | yes | string | "/downloads/fixtures/data/Archives/Internet Arc… |
| `d.chunk_size` | yes | int | 16384 |
| `d.size_chunks` | yes | int | 2 |
| `d.completed_chunks` | yes | int | 2 |
| `d.bitfield` | yes | string | "C0" |
| `d.chunks_seen` | yes | string | "0000" |
| `d.priority` | yes | int | 2 |
| `d.throttle_name` | yes | string | "" |
| `d.timestamp.started` | yes | int | 1793497403 |
| `d.timestamp.finished` | yes | int | 1793497403 |
| `d.tracker_size` | yes | int | 1 |
| `d.size_files` | yes | int | 1 |
| `d.is_multi_file` | yes | int | 0 |
| `d.is_private` | yes | int | 0 |
| `d.free_diskspace` | yes | int | 1721313394688 |
| `d.connection_current` | yes | string | "seed" |
| `d.skip.total` | yes | int | 0 |
| `d.chunks_hashed` | yes | int | 2 |

## Tracker fields (`t.multicall`)

| Method | Exists | Type | Sample |
|---|---|---|---|
| `t.url` | yes | string | "http://academictorrents.com.invalid/announce" |
| `t.group` | yes | int | 0 |
| `t.is_enabled` | yes | int | 1 |
| `t.is_busy` | yes | int | 1 |
| `t.scrape_complete` | yes | int | 0 |
| `t.scrape_incomplete` | yes | int | 0 |
| `t.scrape_downloaded` | yes | int | 0 |
| `t.activity_time_next` | yes | int | 0 |
| `t.activity_time_last` | yes | int | 0 |
| `t.failed_counter` | yes | int | 0 |
| `t.success_counter` | yes | int | 0 |
| `t.latest_event` | yes | int | 2 |
| `t.normal_interval` | yes | int | 0 |
| `t.type` | yes | int | 1 |

## File fields (`f.multicall`)

| Method | Exists | Type | Sample |
|---|---|---|---|
| `f.path` | yes | string | "Internet Archive scan 1967 - part 0" |
| `f.frozen_path` | yes | string | "/downloads/fixtures/data/Archives/Internet Arc… |
| `f.size_bytes` | yes | int | 26468 |
| `f.size_chunks` | yes | int | 2 |
| `f.completed_chunks` | yes | int | 2 |
| `f.priority` | yes | int | 1 |

## Peer fields (`p.multicall`)

| Method | Exists | Type | Sample |
|---|---|---|---|
| `p.address` | yes | — | (no rows for this torrent) |
| `p.port` | yes | — | (no rows for this torrent) |
| `p.id` | yes | — | (no rows for this torrent) |
| `p.client_version` | yes | — | (no rows for this torrent) |
| `p.completed_percent` | yes | — | (no rows for this torrent) |
| `p.down_rate` | yes | — | (no rows for this torrent) |
| `p.up_rate` | yes | — | (no rows for this torrent) |
| `p.down_total` | yes | — | (no rows for this torrent) |
| `p.up_total` | yes | — | (no rows for this torrent) |
| `p.is_encrypted` | yes | — | (no rows for this torrent) |
| `p.is_incoming` | yes | — | (no rows for this torrent) |
| `p.is_snubbed` | yes | — | (no rows for this torrent) |

## Commands and globals

| Method | Exists |
|---|---|
| `d.multicall2` | yes |
| `t.multicall` | yes |
| `f.multicall` | yes |
| `p.multicall` | yes |
| `system.multicall` | yes |
| `d.start` | yes |
| `d.stop` | yes |
| `d.pause` | yes |
| `d.resume` | yes |
| `d.close` | yes |
| `d.erase` | yes |
| `d.check_hash` | yes |
| `d.tracker_announce` | yes |
| `d.tracker.insert` | yes |
| `d.custom.set` | yes |
| `d.custom1.set` | yes |
| `d.directory.set` | yes |
| `d.directory_base.set` | yes |
| `d.throttle_name.set` | yes |
| `d.update_priorities` | yes |
| `f.priority.set` | yes |
| `t.is_enabled.set` | yes |
| `p.banned.set` | yes |
| `p.disconnect` | yes |
| `load.raw` | yes |
| `load.raw_start` | yes |
| `load.raw_start_verbose` | yes |
| `load.start` | yes |
| `load.normal` | yes |
| `throttle.global_down.max_rate` | yes |
| `throttle.global_down.max_rate.set` | yes |
| `throttle.global_down.max_rate.set_kb` | yes |
| `throttle.global_up.max_rate.set` | yes |
| `throttle.global_down.rate` | yes |
| `throttle.global_down.total` | yes |
| `throttle.up.max` | yes |
| `throttle.down` | yes |
| `throttle.up` | yes |
| `dht.statistics` | yes |
| `network.listen.port` | yes |
| `network.port_range` | yes |
| `view.add` | yes |
| `view.filter` | yes |
| `view.filter_all` | yes |
| `view.list` | yes |
| `view.size` | yes |
| `system.client_version` | yes |
| `system.library_version` | yes |
| `system.api_version` | yes |
| `execute.throw` | yes |
| `execute.capture` | yes |

## Probes

- `throttle.global_down.max_rate.set 1048576` reads back as `1048576` (so the unit is bytes/s).
- `d.size_chunks` = 2; `d.chunks_seen` has 4 chars; `d.bitfield` has 2 chars.
- `dht.statistics` (DHT disabled in the test daemon) returns: `{"active":0,"dht":"disable","throttle":""}`
- `load.raw` over JSON-RPC with non-UTF-8 bytes: `"{\"error\":{\"code\":-32700,\"message\":\"[jso…`

