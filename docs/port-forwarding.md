# Port forwarding

Peers find rtorrent through its listening port (Settings › Connection, "Listening port"; the status bar shows it). If other peers can't connect to that port, rtorrent still downloads and seeds through the connections it makes itself, but it reaches fewer peers, and two peers that both can't accept connections can't talk to each other at all.

## What the status bar tells you

Blackbird's web server looks for evidence every five minutes (plan E32.3):

- **open:** a peer connected to rtorrent in the last hour, so the port is reachable from outside.
- **probably closed:** torrents have been active for an hour and no peer has connected to rtorrent. The port is likely not forwarded, or a firewall blocks it. Quiet swarms can cause this too, so treat it as a hint.
- **closed:** the external check (below) couldn't reach the port.
- **unknown:** not enough activity yet to tell.

rtorrent has no way to test its own port, so this is inferred from its peers: it reads which of the connected peers came in (`p.is_incoming`) for up to 50 active torrents.

## Opening the port

1. **Router:** forward the listening port (TCP, and UDP for uTP and DHT) to the machine running rtorrent. Routers call this port forwarding, virtual servers or NAT rules; UPnP or NAT-PMP may do it automatically if rtorrent's host supports them.
2. **Firewall:** allow incoming connections to that port on the machine running rtorrent (for example `ufw allow 51413`).
3. **Containers:** publish the port from the container (`-p 51413:51413 -p 51413:51413/udp`), and keep rtorrent's `network.port_range` to that single port.
4. **VPN:** many VPNs block incoming connections unless you enable their port forwarding; use the port they assign as rtorrent's listening port.
5. **Carrier-grade NAT:** some internet providers share one public address between customers, and no router setting helps; ask the provider for a public address, or use a VPN with port forwarding.

## Checking from outside

The server can ask an external service whether the port answers. It is off by default because it tells that service your address and port. Set it in `config.toml`:

```toml
[port_check]
external_url = "https://checker.example/?port={port}"
```

`{port}` becomes rtorrent's listening port. The service must answer JSON with a boolean `open`, or text containing "open" or "closed". Its answer takes precedence over the inference above while it is recent.
