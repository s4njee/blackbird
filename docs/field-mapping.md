# rtorrent field mapping

How each field in the design maps to rtorrent 0.15 RPC. Each row was checked against rtorrent 0.15.7 in spike S1 ([raw audit](spikes/s1-field-audit.md)). Findings F1–F9 are in [spikes/README.md](spikes/README.md).

## Torrent table and General tab

| UI field | Source | Notes |
|---|---|---|
| Name | `d.name` | |
| Size | `d.size_bytes` | 0 for a magnet still fetching metadata. |
| Progress | `d.completed_bytes / d.size_bytes` | **0 while the torrent is closed** (F5). Keep the last value seen while open. |
| Status | [Shared status rules](spec/status.md) | Inputs: `d.state`, `d.is_open`, `d.is_active`, `d.complete`, `d.hashing`, `d.message`, rates, `d.timestamp.finished`, `d.custom=rstorrent.queued`. Storage errors at start are invisible over RPC (F6). |
| Seeds | `d.peers_complete` (`max(t.scrape_complete)`) | Swarm counts need `t.multicall` per torrent (tier T4). |
| Peers | `d.peers_accounted` (`max(t.scrape_incomplete)`) | |
| Down / Up | `d.down.rate`, `d.up.rate` | bytes/s. |
| ETA | Retained size minus completed bytes, divided by smoothed `d.down.rate` | Rules in [the shared status spec](spec/status.md). |
| Ratio | `d.ratio / 1000` | Integer per-mille. |
| Tracker | host of the first enabled `t.url` | Fetched with T3/T4. |
| Added | `d.load_date` | Unix seconds. Falls back to `d.custom=addtime` (ruTorrent). |
| `#` (queue) | `d.custom=rstorrent.qpos` | rstorrent-managed (E10). |
| Category | `d.custom1` | ruTorrent-compatible label. |
| Time active | — | No rtorrent field. Approximate from `d.timestamp.started` (plan Q5). |
| Downloaded / Uploaded | `d.down.total` / `d.up.total` | Session totals. |
| Connections | `d.peers_connected` (max `d.peers_max`) | Polled with the General tab. |
| Wasted | `d.skip.total` | Bytes discarded (closest available measure). |
| Reannounce | `min(t.activity_time_next) − now` | One flattened column: `cat="$t.multicall=,t.activity_time_next=,cat=|"`. |
| Pieces | `d.size_chunks` × `d.chunk_size`, have `d.completed_chunks` | |
| Completed | `d.timestamp.finished` | 0 if it never finished in this daemon's lifetime. |
| Save path | `d.directory` (`d.base_path` when open) | `d.directory.set` appends the name for multi-file torrents. Use `d.directory_base.set` for an exact path. |
| Info hash v1 | `d.hash` | Upper-case hex. |
| Piece map | `d.bitfield` | Hex, MSB first (F3). **Empty string while the torrent is closed.** No in-progress chunk list: a partial cell is shaded by the share of its chunks present. |
| Availability | `d.chunks_seen` | 2 hex digits per chunk (F3). |

## Detail tabs

| Tab | Call | Fields |
|---|---|---|
| Peers | `p.multicall <hash> "" …` | `p.address`, `p.port`, `p.client_version`, `p.completed_percent`, `p.down_rate`, `p.up_rate`, `p.down_total`, `p.up_total`, `p.is_encrypted`, `p.is_obfuscated`, `p.is_incoming`, `p.is_snubbed`, `p.is_preferred`, `p.is_unwanted`, `p.peer_rate`. No choke/interest state. Ban: `p.banned.set` (then `p.disconnect`). Kick: `p.disconnect`. Target `HASH:p<id>`. |
| Files | `f.multicall <hash> "" …` | `f.path`, `f.size_bytes`, `f.size_chunks`, `f.completed_chunks`, `f.priority` (0 skip, 1 normal, 2 high). Set with `f.priority.set HASH:f<i>`, then `d.update_priorities`. |
| Trackers | `t.multicall <hash> "" …` | `t.url`, `t.group` (tier), `t.is_enabled`, `t.is_busy`, `t.scrape_complete`, `t.scrape_incomplete`, `t.activity_time_next`, `t.failed_counter`, `t.success_counter`, `t.type`. Add with `d.tracker.insert`. Toggle with `t.is_enabled.set HASH:t<i>`. |
| Log | — | Client-side (E2.6). rtorrent only writes its own log file. |

## Status bar and globals

| Field | Source |
|---|---|
| DHT nodes | `dht.statistics` → `nodes` (only `{active, dht, throttle}` when DHT is disabled). |
| PeX | `protocol.pex` (0/1). Shown as a pseudo-row in the Trackers tab. rtorrent has no LSD. |
| Listen port | `network.listen.port` |
| Free space | `d.free_diskspace` on any torrent in the default directory (F2), or `statvfs` on local profiles. |
| ↓ / ↑ now | `throttle.global_down.rate`, `throttle.global_up.rate` |
| Caps | `throttle.global_down.max_rate`, `throttle.global_up.max_rate`. bytes/s, 0 = unlimited (F1). |
| Session totals | `throttle.global_down.total`, `throttle.global_up.total` |

## Calling conventions

- Every command that acts on a download takes the **target as its first parameter**. Global commands take `""`. This holds for both XML-RPC and JSON-RPC.
- `d.multicall2 "" <view> "d.field=" …` returns one row per download in the view.
- Command strings passed to `load.*` and `view.filter` use rtorrent syntax (`cmd=arg,arg`). Values containing spaces must be quoted (F7).
- `load.raw*` takes `<base64>` data, so it is XML-RPC only (F4).

## Web and desktop v2 capability audit

W-S5 used an isolated Docker rtorrent 0.15.7 instance and two paused one-byte fixture torrents with private flags 0 and 1.

| Capability | Verified mapping |
|---|---|
| Daemon uptime | `system.startup_time` returns method-not-found. The advertised time methods report current time. Leave daemon uptime unavailable when the start timestamp is unknown. |
| Torrent priority | `d.priority <hash>` and `d.priority.set <hash> <value>`. Round-tripped 0–3 with `d.priority_str` returning off, low, normal, high. |
| Sequential download | The method catalogue contains no sequential setting. Hide the option. |
| Daemon-side variables | `method.insert "" name string initial` and `method.insert "" name value 7` both register a public getter; `name.set "" next` round-trips the string. The variables live in the running daemon and the empty target is required for calls that take arguments. |
| Completion hook | `method.set_key "" event.download.finished rstorrent_m10_audit "cat=finished"` registers an entry. `method.has_key "" event.download.finished rstorrent_m10_audit` returned 1 and `method.list_keys` included the entry. Moving data is covered by E26.1. |
| Seeding ratios | Use `group2.seeding.ratio.min`, `.max`, and `.upload` with matching `.set` methods. Round-tripped 225 and 375 percent plus 1,048,576 bytes. Enable and disable with `group.seeding.ratio.enable` and `.disable`. |
| Private flag | `d.is_private <hash>` returned 0 on the public fixture and 1 on the private fixture. |

To repeat the audit, start the Docker harness described in the [workspace README](../README.md). Load paused fixtures with `rstorrent-cli add --paused` and use `rstorrent-cli call` with the arguments above. Use `system.listMethods` to check the catalogue. Change mutable keys on a dedicated test daemon. See the [upstream ratio documentation](https://github.com/rakshasa/rtorrent/wiki/Common-Tasks-in-rTorrent#stop-torrents-after-reaching-a-specified-upload-ratio) for units and scheduling.

## Shared multicall field catalogue

The order below matches the desktop field enums and both recorded response formats.
The kind describes the wire scalar and the unit describes the value before formatting.
String-valued custom fields may be empty before a client has set them.

### Download fields

- `d.hash` — string, hash
- `d.name` — string, text
- `d.size_bytes` — integer, bytes
- `d.completed_bytes` — integer, bytes
- `d.left_bytes` — integer, bytes
- `d.down.rate` — integer, bytes/s
- `d.up.rate` — integer, bytes/s
- `d.down.total` — integer, bytes
- `d.up.total` — integer, bytes
- `d.ratio` — integer, per-mille
- `d.state` — integer, enum
- `d.is_open` — integer, flag
- `d.is_active` — integer, flag
- `d.complete` — integer, flag
- `d.is_hash_checking` — integer, flag
- `d.hashing` — integer, enum
- `d.message` — string, text
- `d.peers_complete` — integer, count
- `d.peers_accounted` — integer, count
- `d.peers_connected` — integer, count
- `d.peers_not_connected` — integer, count
- `d.custom1` — string, text
- `d.load_date` — integer, Unix seconds
- `d.creation_date` — integer, Unix seconds
- `d.directory` — string, path
- `d.directory_base` — string, path
- `d.base_path` — string, path
- `d.chunk_size` — integer, bytes
- `d.size_chunks` — integer, count
- `d.completed_chunks` — integer, count
- `d.bitfield` — string, hex bitfield
- `d.chunks_seen` — string, hex bytes
- `d.priority` — integer, enum
- `d.throttle_name` — string, text
- `d.timestamp.started` — integer, Unix seconds
- `d.timestamp.finished` — integer, Unix seconds
- `d.tracker_size` — integer, count
- `d.size_files` — integer, count
- `d.is_multi_file` — integer, flag
- `d.is_private` — integer, flag
- `d.free_diskspace` — integer, bytes
- `d.skip.total` — integer, bytes
- `d.peers_max` — integer, count
- `cat="$t.multicall=,t.activity_time_next=,cat=|"` — string, pipe-delimited Unix seconds
- `d.custom=addtime` — string, Unix seconds
- `d.custom=rstorrent.qpos` — string, count
- `d.custom=rstorrent.queued` — string, flag
- `d.custom=rstorrent.paused` — string, flag
- `d.custom=rstorrent.forced` — string, flag
- `cat="$t.multicall=,t.url=,cat=|"` — string, pipe-delimited URLs
- `cat="$t.multicall=,t.is_enabled=,cat=:,t.scrape_complete=,cat=:,t.scrape_incomplete=,cat=:,t.failed_counter=,cat=|"` — string, pipe-delimited scrape tuples

### Tracker fields

- `t.url` — string, URL
- `t.group` — integer, enum
- `t.is_enabled` — integer, flag
- `t.is_busy` — integer, flag
- `t.scrape_complete` — integer, count
- `t.scrape_incomplete` — integer, count
- `t.scrape_downloaded` — integer, count
- `t.activity_time_next` — integer, Unix seconds
- `t.activity_time_last` — integer, Unix seconds
- `t.failed_counter` — integer, count
- `t.success_counter` — integer, count
- `t.latest_event` — integer, enum
- `t.normal_interval` — integer, seconds
- `t.type` — integer, enum

### File fields

- `f.path` — string, path
- `f.frozen_path` — string, path
- `f.size_bytes` — integer, bytes
- `f.size_chunks` — integer, count
- `f.completed_chunks` — integer, count
- `f.priority` — integer, enum

### Peer fields

- `p.id` — string, identifier
- `p.address` — string, IP address
- `p.port` — integer, TCP port
- `p.client_version` — string, text
- `p.completed_percent` — integer, percent
- `p.down_rate` — integer, bytes/s
- `p.up_rate` — integer, bytes/s
- `p.down_total` — integer, bytes
- `p.up_total` — integer, bytes
- `p.is_encrypted` — integer, flag
- `p.is_incoming` — integer, flag
- `p.is_snubbed` — integer, flag
- `p.is_obfuscated` — integer, flag
- `p.is_preferred` — integer, flag
- `p.is_unwanted` — integer, flag
- `p.peer_rate` — integer, bytes/s
