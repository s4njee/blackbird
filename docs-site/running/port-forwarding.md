# Port forwarding

Other BitTorrent clients connect to rtorrent on its **listening port** (51413 unless you chose another in `blackbird init` or Settings › Connection). If they can't, rtorrent still works through the connections it opens itself, but it finds fewer peers.

## The status bar

The port's state shows in the status bar:

| State | Means |
|---|---|
| open | a peer connected in the last hour: the port is reachable |
| probably closed | torrents were active for an hour and no peer connected; the port likely isn't forwarded |
| closed | the external check (below) couldn't reach it |
| unknown | not enough activity to tell yet |

## Opening the port

1. **Router**: forward the port, TCP and UDP, to the machine running Blackbird. Look for "port forwarding", "virtual servers" or "NAT".
2. **Firewall**: allow incoming connections to the port, for example `sudo ufw allow 51413`.
3. **Container**: publish it: `-p 51413:51413 -p 51413:51413/udp`.
4. **VPN**: many VPNs block incoming connections unless you turn on their port forwarding; use the port they give you as the listening port.
5. **Shared address**: some providers share one public address between customers (carrier-grade NAT); no router setting helps. Ask for a public address, or use a VPN with port forwarding.

## Checking from outside

An external service can test the port. It's off by default, because it tells that service your address:

```toml
[port_check]
external_url = "https://checker.example/?port={port}"
```
