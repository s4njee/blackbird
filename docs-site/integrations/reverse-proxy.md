# Reverse proxies and base paths

To reach the console from other machines, put a web server with TLS in front of it and keep Blackbird listening on `127.0.0.1`. Tell Blackbird the proxy's address so it trusts the client details the proxy forwards:

```toml
listen = "127.0.0.1:8080"
trusted_proxies = ["127.0.0.1"]
```

**Caddy**:

```text
torrents.example.com {
    reverse_proxy 127.0.0.1:8080
}
```

**nginx** (the live view uses a WebSocket, so pass the upgrade headers):

```nginx
location / {
    proxy_pass http://127.0.0.1:8080;
    proxy_http_version 1.1;
    proxy_set_header Upgrade $http_upgrade;
    proxy_set_header Connection "upgrade";
    proxy_set_header Host $host;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
    proxy_set_header X-Forwarded-Proto $scheme;
}
```

## Under a path

To serve the console under a path such as `https://example.com/torrents/`, set `base_path = "/torrents"` and proxy that path without stripping it.
