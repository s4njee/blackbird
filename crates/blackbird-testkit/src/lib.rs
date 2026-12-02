//! Test support for rstorrent.
//!
//! - [`mock`]: an in-process rtorrent stand-in speaking SCGI with XML-RPC and JSON-RPC, backed
//!   by a simulated swarm (plan E0.4).
//! - [`fixtures`]: generate synthetic `.torrent` files plus payload data, and bulk-load them
//!   into a real daemon (plan E0.3).
//! - [`docker`]: start and stop the rtorrent 0.15 container used by integration tests (E0.2).
//! - [`spikes`]: the measurements behind the M0 spikes S1–S3 (E0.5).
//! - [`record`]: capture real daemon responses as `rtorrent-rpc` test fixtures (E1.5).

/// Bencode lives in `blackbird-core`; re-exported for the fixture code.
pub use blackbird_core::bencode;
pub mod docker;
pub mod fixtures;
pub mod mock;
pub mod names;
pub mod record;
pub mod spikes;
