# Shared rTorrent RPC recordings

These XML-RPC and JSON-RPC response pairs come from rTorrent 0.15.7. Rust conformance tests and the Go RPC client use them to check equivalent results. For the field order, use the field enums and their typed mappings in [recorded.rs](../recorded.rs).

| Basename | Coverage |
|---|---|
| `client_version` | Scalar daemon version string |
| `d_multicall2_all` | All supported download fields for 50 fixture torrents |
| `dht_statistics` | Global DHT statistics as a struct/object |
| `f_multicall_all` | Every file field on a multi-file torrent |
| `p_multicall_all` | Peer result shape from a daemon with no connected peers |
| `t_multicall_all` | Tracker rows including multiple trackers |
| `multicall_mixed` | Mixed successes and a fault in a single multicall |
| `fault_no_method` | Unknown method fault |
| `fault_unknown_hash` | Unknown torrent hash fault |

The [workspace README](../../../../README.md) gives the recording procedure. Keep the response pairs together when regenerating them.
