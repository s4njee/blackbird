# ADR-0010: Web console sign-in and request security

- Status: accepted (E15.2)
- Date: 2026-11-28

## Context

rtorrent's RPC can run shell commands, so anyone who controls the web console controls the machine (plan §4.6). The console must be safe to expose on a network, keep working behind reverse proxies, and remain usable from scripts.

## Decision

1. **Users.** `users.toml` (default `$XDG_DATA_HOME/blackbird/users.toml`, mode 0600) holds names, a role (`admin` only in 2.0) and argon2id hashes in PHC format: 64 MiB, 3 passes, 2 lanes, 16-byte salt, 32-byte key. At most four hashes run at once. `blackbird user add|passwd|remove|list` edits the file; the server reloads it when its mtime changes. Unknown users are checked against a dummy hash so timing doesn't reveal which names exist.
2. **First run.** With no users, `serve` logs a one-time setup link (`/login?setup=<token>`) that creates the first account and is then spent. The token lives only in memory.
3. **Sessions.** The cookie `blackbird_session` (`rstorrent_session` before E33.2, still accepted and renamed on the next request) carries 256 random bits: `HttpOnly`, `SameSite=Strict`, `Path=<base>/`, `Secure` when the browser connected over HTTPS (directly or through a trusted proxy's `X-Forwarded-Proto`). The server stores only the SHA-256 of the id, in `sessions.json` (mode 0600), so sessions survive restarts and the file holds no bearer tokens. Sessions end after `auth.session_idle` (7 days) without use or `auth.session_max` (30 days) after sign-in. Each session records a fingerprint of the password hash, so removing a user or changing a password, even from the CLI, ends their sessions at once.
4. **CSRF.** Every mutation needs the session's random CSRF token in `X-CSRF-Token`, plus an `Origin` that matches the address the request was sent to (using `X-Forwarded-Proto`/`-Host` only from trusted proxies). A missing Origin is accepted because browsers always send one on cross-site POSTs and WebSocket upgrades, so its absence means a non-browser client that can't use a victim's cookies. Sign-in, setup and sign-out check Origin only.
5. **Rate limiting.** Failed sign-ins are counted per client address and per user name. Three are free; each further failure doubles the wait from 1 s up to 5 minutes (HTTP 429 with `Retry-After`). Counters reset on success or after 15 quiet minutes. Failures are logged with the user and address.
6. **Reverse-proxy sign-in.** With `auth.trusted_header` set, that header names the user, but only on requests from `trusted_proxies`. Those users get a CSRF token derived by HMAC from a per-process secret.
7. **No sign-in.** `serve --no-auth` turns sign-in off and is refused unless `listen` is a loopback address. CSRF and Origin checks still apply.

## Consequences

- Restarting the server keeps sessions but invalidates proxy and `--no-auth` CSRF tokens; the browser fetches a new one from `GET /api/v1/session`.
- Scripts sign in with `POST /api/v1/session`, keep the cookie, and send the returned `csrfToken` on mutations.
- One account role exists; the role field allows read-only users later (plan Q8).
