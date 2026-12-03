//! Client for rtorrent's RPC interface.
//!
//! - Transports: SCGI over Unix sockets, TCP and SSH (a managed `ssh -L` tunnel), HTTP(S)
//!   with keep-alive, basic auth and certificate pinning ([`Endpoint`], [`ClientBuilder`]).
//! - Codecs: XML-RPC (rtorrent's tinyxml2 dialect) and JSON-RPC 2.0, as a [`Value`] tree or
//!   streamed straight into typed rows ([`rows`]).
//! - A typed command layer ([`cmd`]) so field lists and decoders can't drift apart.
//!
//! The server-side halves of each codec (`decode_call`, `encode_response`) live here too so
//! the mock daemon in `blackbird-testkit` speaks exactly the same wire format.

mod client;
pub mod cmd;
mod endpoint;
mod error;
pub mod jsonrpc;
pub mod move_rule;
pub mod rows;
pub mod scgi;
pub mod ssh;
pub mod tls;
#[doc(hidden)]
pub mod transport;
mod value;
pub mod xmlrpc;

pub use client::{
    Call, Client, ClientBuilder, DEFAULT_CONCURRENCY, DEFAULT_MULTICALL_TIMEOUT, DEFAULT_TIMEOUT,
    Protocol,
};
pub use endpoint::{Endpoint, HttpUrl};
pub use error::{Error, Result};
pub use value::Value;
