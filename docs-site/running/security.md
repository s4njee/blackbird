# Security model

Blackbird controls rtorrent, and rtorrent can run commands on the machine it runs on, so treat access to either as access to the machine.

- **rtorrent's socket** is private to your user: Blackbird's own rtorrent keeps it in a folder only you can open. Never expose rtorrent's RPC (SCGI or HTTP) to a network without a password and TLS in front.
- **The console** always asks for a password, unless you turned sign-in off for loopback-only use. Passwords are stored as Argon2id hashes; sessions are random 256-bit cookies, `HttpOnly` and `SameSite=Strict`, and every change also needs a per-session token, so other websites can't act for you.
- **Over a network**, use TLS ([TLS](../integrations/tls), or a [reverse proxy](../integrations/reverse-proxy)). `blackbird config check` warns otherwise.
- **Files**: moving and deleting data only happen inside the download roots, after resolving links, so a torrent can't be used to delete files elsewhere.
- **Every action** is written to the server's log with the user who did it.

The design and its reasons: [ADR-0010](https://github.com/s4njee/blackbird/blob/main/docs/adr/0010-web-security-model.md).
