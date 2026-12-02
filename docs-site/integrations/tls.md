# TLS

Blackbird can serve HTTPS itself. Give it a certificate and key in PEM format:

```toml
listen = "0.0.0.0:8443"

[tls]
cert = "/etc/blackbird/fullchain.pem"
key = "/etc/blackbird/privkey.pem"
```

Restart Blackbird after renewing the certificate. For automatic certificates, a [reverse proxy](./reverse-proxy) such as Caddy is usually simpler.

`blackbird config check` warns when the console accepts plain HTTP from other machines: passwords and session cookies would cross the network unencrypted.
