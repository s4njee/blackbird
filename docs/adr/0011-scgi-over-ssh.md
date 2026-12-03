# ADR-0011: SCGI over SSH through a managed `ssh -L` tunnel

- Status: accepted (E25.2)
- Date: 2026-12-03

## Context

Many people run rtorrent on a seedbox. Its RPC is a Unix socket there, and reaching it from home meant exposing SCGI on a TCP port (no authentication, and rtorrent's RPC can run commands) or putting a web server with basic auth in front of it. Every seedbox user already has SSH access, with keys in an agent and hosts in `~/.ssh/config`. The desktop app should use that: `ssh://user@host[:port]/path/to/rpc.socket`, with nothing installed or opened on the server.

The choices were an SSH library in the app (russh, or libssh2 through ssh2-rs), or the system's `ssh` client running a forward.

## Decision

1. **The system's `ssh`, not a library.** The client runs `ssh -N -o BatchMode=yes -o ExitOnForwardFailure=yes -o StreamLocalBindUnlink=yes -o StreamLocalBindMask=0177 -o ServerAliveInterval=15 -L <local socket>:<remote socket> [-p port] [user@]host`. It reads the user's `~/.ssh/config` (aliases, `ProxyJump`, identity files, `ControlMaster`), uses their agent (including hardware keys and the macOS keychain), and checks host keys against their `known_hosts`, all exactly as their terminal does. A library would have to reimplement that configuration and agent handling and would still behave differently from the `ssh` people test with. `BLACKBIRD_SSH` names another program (the integration tests use a wrapper with their own key).
2. **Never a prompt.** `BatchMode=yes` means ssh never asks for a password, a passphrase or a new host key; it fails instead. An unknown or changed host key is never accepted by Blackbird: the error tells the user to connect once with `ssh` in a terminal (or `ssh-keygen -R` for a changed key).
3. **A private local socket.** The forward listens on `$XDG_RUNTIME_DIR/blackbird/ssh-<hash>.sock` (the temporary folder where there is no runtime dir, as on macOS), in a `0700` folder, created `0600` by ssh. Requests then go over it as plain SCGI, the same code as a local socket.
4. **Lifetime.** The tunnel belongs to the RPC client: it opens on the first request (with its own 15 s limit, before the request's timeout starts) and is killed, and its socket removed, when the client is dropped. If ssh exits, requests fail as transport errors; the engine's reconnect loop, with its existing backoff (1 s doubling to a minute), builds a new client and so a new tunnel.
5. **Errors in ssh's words.** ssh's stderr is read continuously and mapped to `SshError`: not installed, host key unknown, host key changed, login refused (`Permission denied`), unreachable (resolution, refused, timed out, no route), and the remote socket not opening. OpenSSH's server doesn't say why a forward failed (it reports only "open failed" for a missing socket and for forwarding turned off), so that error names both causes: rtorrent not running at that path, and `AllowStreamLocalForwarding` off.
6. **Latency** comes from the engine as for every transport (its fastest RPC in the last 10 s), and the status bar shows "SCGI over SSH · N ms".

## Consequences

- Needs an `ssh` client on the user's machine (standard on Linux and macOS) and `AllowStreamLocalForwarding` on the server (OpenSSH's default).
- Keys with passphrases work through the agent only; a key that would need typing a passphrase fails with "login refused". The Connect sheet (E25.3) lists the agent's keys.
- One `ssh` process per connected SSH server, a few MB each. A `ControlMaster` in the user's config makes reconnects instant.
- The web server doesn't use this: it runs next to rtorrent.
- Tested end to end against an OpenSSH sidecar in the Docker harness (`docker/rtorrent-0.15/sshd`): a working tunnel and the unknown-host, refused-key and missing-socket errors.
