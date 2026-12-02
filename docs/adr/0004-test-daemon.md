# ADR-0004: Test daemon and fixtures

- Status: accepted (M0)
- Date: 2026-10-31

## Decision

- Integration tests run against rtorrent **0.15.7** and libtorrent 0.15.7, built from upstream tags in `docker/rtorrent-0.15` with the tinyxml2 XML-RPC backend (JSON-RPC is built in). Override the tag with `RTORRENT_VERSION`.
- rtorrent allows only one SCGI listener, so the daemon listens on a Unix socket in a bind-mounted directory. A `socat` sidecar exposes it on TCP (`127.0.0.1:15000`), and an nginx sidecar serves `/RPC2` with basic auth (`127.0.0.1:18080`) for the HTTP transport (E1.2).
- The daemon runs as the host user so the socket and payload files belong to them. The socket is mode 0666 so nginx (a different uid) can connect. This is test-only.
- DHT, PEX and UDP trackers are off, and fixture trackers use `.invalid` hosts, so tests never reach the network.
- Fixtures carry libtorrent fast-resume data, so 10k torrents settle immediately instead of queueing hash checks (S1 F8).
- The mock daemon in `blackbird-testkit` mirrors rtorrent's calling conventions, views and per-protocol fault codes. The integration suite checks the fault codes against the real daemon.
