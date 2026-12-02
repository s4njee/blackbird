# Signing in through a proxy

If a proxy already signs people in (Authelia, Authentik, oauth2-proxy, a VPN gateway), Blackbird can take the user name from a header it sets, instead of asking for a password:

```toml
trusted_proxies = ["127.0.0.1"]

[auth]
trusted_header = "Remote-User"
```

Blackbird only believes the header from the addresses in `trusted_proxies`; from anywhere else it's ignored, so make sure the console isn't reachable around the proxy. Users signed in this way are admins.
