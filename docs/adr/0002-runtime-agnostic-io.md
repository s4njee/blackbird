# ADR-0002: Runtime-agnostic async I/O

- Status: accepted (M0)
- Date: 2026-10-31

## Context

GPUI ships its own executor. A second runtime (tokio) would mean another thread pool and bridging between the two.

## Decision

`rtorrent-rpc` uses `async-net`, `async-io` and `futures-lite`. Its futures run on any executor: GPUI's background executor in the app, `smol::block_on` in the CLI, the testkit and the tests. Timeouts use `async_io::Timer`. Each request opens a fresh connection, because rtorrent closes the socket after every SCGI response.

## Consequences

- No tokio in the dependency tree for M0. HTTP(S) transport (E1.2) must pick a client that works without tokio, or use a minimal HTTP/1.1 implementation over `async-net` plus `futures-rustls`.
