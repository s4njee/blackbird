//! Blackbird's domain model.
//!
//! - [`profile`]: connection profiles, the config file and the password store (E1.6).
//! - [`connect`]: protocol negotiation, "Test connection" and socket discovery (E1.6).
//!
//! - [`status`]: the UI status of a torrent (E2.3).
//! - [`store`]: the in-memory torrent store and its deltas (E2.1).
//! - [`rows`]: the multicall row shapes the poller requests (§3.3).
//! - [`history`]: 5-minute speed history (E2.5). [`log`]: the client event log (E2.6).
//! - [`engine`]: the polling engine that ties it together (E2.2, E2.4, E2.7).
//! - [`legacy`]: reading settings made under the old name, rstorrent (E33.1).
//! - [`managed`]: the rtorrent Blackbird runs, found or started by the desktop app (E35.4).

pub mod activity;
pub mod bencode;
pub mod connect;
pub mod detail;
pub mod engine;
pub mod format;
pub mod history;
mod info_hash;
pub mod legacy;
pub mod log;
pub mod managed;
pub mod paths;
pub mod profile;
pub mod queue;
mod queue_lease;
pub mod rows;
pub mod status;
pub mod store;
pub mod torrent;
pub mod transfer_schedule;

pub use connect::{ConnectError, ConnectionReport, connect, detect_sockets, test_connection};
pub use engine::{
    Action, AddRequest, AddSource, DetailTab, Engine, EngineConfig, EngineHandle, Event, engine,
};
pub use info_hash::{InfoHash, ParseInfoHashError};
pub use profile::{Config, KeyringStore, MemoryStore, Profile, ProtocolPreference, SecretStore};
pub use status::Status;
pub use store::{Changed, RowId, Store, StoreDelta};
