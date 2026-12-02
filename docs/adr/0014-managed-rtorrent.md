# ADR-0014: Blackbird runs its own rtorrent

- Status: accepted (E35.1)
- Date: 2026-12-02

## Context

Until now the user installed rtorrent 0.15, configured an RPC socket with the right permissions, kept it running, and pointed Blackbird at it. That is the hardest part of installing Blackbird, and the part the docs would spend most words on. Release archives now carry an rtorrent built from pinned sources (E34.1, `libexec/blackbird/rtorrent`), so Blackbird can run it. People who already run rtorrent, often on another machine or under a service account, must keep working unchanged.

## Decision

1. **Managed unless pointed elsewhere.** With `[daemon] url` set, Blackbird connects to that rtorrent as before. Without it, `blackbird serve` starts and supervises its own rtorrent and connects to it over a Unix socket. `[rtorrent] managed = false` turns that off (the console then shows rtorrent as disconnected, as before).
2. **Which binary.** `[rtorrent] binary`, else `../libexec/blackbird/rtorrent` next to the `blackbird` executable (release archives, `make install`), else `rtorrent` on `PATH`. A version other than 0.15.x is logged as a warning, as the desktop app does.
3. **Where it lives.** Everything rtorrent writes, apart from downloads, lives in `<state>/blackbird/rtorrent/`: `rtorrent.rc` (generated), `settings.rc` (saved settings), `custom.rc` (the user's, imported last and never written), `session/`, `rpc.socket` and `rtorrent.log`. The folder is `0700`, so only the user can reach the socket; rtorrent's RPC can run commands. Downloads go to `[rtorrent] downloads` (default `~/Downloads`), which also becomes the only download root when `download_roots` is empty.
4. **The generated config.** `rtorrent.rc` is rewritten at every start from `[rtorrent]`: session and download folders, the socket, the listening port (`port`, default 51413, fixed rather than random so it can be forwarded), DHT and PeX (on by default), UDP trackers, the XML-RPC size limit, `system.daemon.set = true`, and imports of `settings.rc` and `custom.rc`. On macOS it also sets `network.bind_address.set = 0.0.0.0`: rtorrent listens on `[::]` by default, which on macOS (unlike Linux) accepts only IPv6, so no IPv4 peer could connect in; found by the install smoke test on GitHub's macOS runner. Incoming IPv6 is the cost there.
5. **Settings survive restarts.** rtorrent forgets settings changed over RPC when it restarts. Blackbird writes the console's generated configuration (`settings.Snippet`, the same text the Advanced settings page shows) to `settings.rc` every 5 minutes while connected and before a clean stop, so the next start restores the limits, the ratio group and the move rule.
6. **Supervision.** The supervisor starts `rtorrent -n -o import=rtorrent.rc` in its own process group (Ctrl-C reaches Blackbird, which then stops rtorrent cleanly) with stdout and stderr appended to `rtorrent.log`. If rtorrent exits, it is restarted after 1 s, doubling to 1 minute, and the delay resets once it has run for 5 minutes. Its exit and each restart are logged. The engine's own reconnect logic covers the gap.
7. **Stopping.** On shutdown Blackbird saves `settings.rc`, sends SIGTERM (rtorrent's normal shutdown: it saves the session and tells trackers it stopped), waits up to 20 s, then SIGKILL. A stale `session/rtorrent.lock` from a crashed rtorrent is removed before a restart; Blackbird knows the process is gone.
8. **Orphans.** If an rtorrent already answers on the socket when Blackbird starts (left running when Blackbird was killed), Blackbird asks it to shut down (`system.shutdown.normal`) and waits for the socket to go away before starting its own, so two rtorrents never share a session. On Linux the child also gets `SIGTERM` when Blackbird dies (`Pdeathsig`).

## Consequences

- `blackbird serve` with an empty config gives a working client. `blackbird init` (E35.2) only has to ask for the downloads folder, the port and the first user.
- The desktop app can connect to the same socket (E35.4); it is a normal rtorrent socket.
- Settings changed in the last 5 minutes before a crash (not a clean stop) are lost on restart; torrents aren't, as rtorrent writes each one to its session folder when it is added.
- Users who want rtorrent running without Blackbird (seeding while the server is stopped) keep using `[daemon] url` with their own service; `docs/rtorrent.service` remains for them.
- The managed rtorrent is visible to the system as an ordinary child process; `blackbird service install` (E35.3) makes the pair start at login.
