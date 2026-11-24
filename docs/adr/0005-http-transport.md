# ADR-0005: Own HTTP/1.1 client for the HTTP(S) transport

- Status: accepted (M1)
- Date: 2026-10-31

## Context

E1.2 needs HTTP(S) with basic auth, keep-alive and an "accept this certificate" pin, to reach rtorrent behind nginx or ruTorrent. ADR-0002 rules out tokio, which most HTTP clients (hyper, reqwest) assume. The traffic is narrow: `POST` to one path on one origin, small requests, and responses up to a few MiB.

## Decision

- `rtorrent-rpc` has a minimal HTTP/1.1 client (`transport.rs`) over `async-net`. It handles `Content-Length`, chunked and close-delimited bodies, `Connection: close`, and HTTP/1.0. It keeps a pool of up to 4 idle connections, and retries once when a reused connection turns out to be dead before any response bytes arrive.
- TLS uses rustls with the **ring** provider (no cmake/nasm), through `futures-rustls`. Trust comes from the system roots (`rustls-native-certs`). Alternatively, a profile pins one certificate by its SHA-256 fingerprint. `tls::probe_fingerprint` fetches the fingerprint for the "accept this certificate?" prompt. Signatures are still verified when pinning.
- Credentials are never part of the URL. They go to `ClientBuilder::basic_auth`, and core reads them from the OS keyring.

## Consequences

- No proxy support, no HTTP/2, no redirects. None are needed for `/RPC2`. Revisit if users ask for proxies.
- The mock has an HTTP(S) front end with auth, chunking and silent idle-connection drops, so all of this is tested without Docker. The integration suite also covers the real nginx sidecar.
