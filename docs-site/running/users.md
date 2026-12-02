# Users and sessions

The console asks everyone for a user name and password. Manage users on the server:

```bash
blackbird user add alex
blackbird user passwd alex
blackbird user remove alex
blackbird user list
```

`--password-stdin` reads the password from standard input, for scripts. Removing a user or changing a password signs that user out everywhere at once.

Each browser that signs in gets a session that lasts until it's unused for `session_idle` (7 days) or reaches `session_max` (30 days) ([config.toml](../reference/config#auth)). Settings › General lists your signed-in devices and signs any of them out. Repeated wrong passwords slow down further attempts, up to five minutes each.

For local use only, `blackbird serve --no-auth` turns sign-in off; it refuses to start unless the console listens on `127.0.0.1`.
