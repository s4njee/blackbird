//! A stand-in for rtorrent 0.15: SCGI over Unix socket and TCP, XML-RPC and JSON-RPC, backed
//! by a simulated set of torrents whose rates and progress change over time.
//!
//! It implements the subset of rtorrent's command surface Blackbird uses (plan §3.5) with
//! rtorrent's calling conventions (target as first param, `d.multicall2 "" view cmd=...`),
//! and can inject latency, faults, dropped connections and hangs. An optional HTTP(S)
//! front end stands in for nginx/ruTorrent's `/RPC2`.

mod dispatch;
mod http;
mod server;
mod sim;

pub use dispatch::Fault;
pub use http::TlsIdentity;
pub use server::{MockConfig, MockServer};
pub use sim::{Sim, SimTorrent, SimTracker};
