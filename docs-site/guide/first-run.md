# First run

Three steps take you from installed to downloading: set up, start, sign in.

## 1. Set up

```bash
blackbird init
```

It asks four questions, each with a default you can accept with Enter:

- **Download torrents to:** the folder downloads go to (`~/Downloads`).
- **Listening port for peers:** the port other BitTorrent clients connect to (51413). Forward it on your router for the best speeds; see [Port forwarding](../running/port-forwarding).
- **Console address:** where the console listens. The default, `127.0.0.1:8080`, is this machine only. To use it from other devices, see [Reverse proxies](../integrations/reverse-proxy) or [TLS](../integrations/tls).
- **Name of the first user,** then a password (at least 8 characters).

It writes `~/.config/blackbird/config.toml`. To set up without questions, for a script or a server:

```bash
printf '%s\n' "$PASSWORD" | blackbird init --downloads /srv/torrents --port 51413 --user admin --password-stdin
```

Without `--user`, the server prints a one-time setup link instead, and the first person to open it creates the first account.

## 2. Start

```bash
blackbird serve
```

Blackbird starts its rtorrent and the console, and prints the console's address. Stop it with Ctrl-C: rtorrent saves its state and stops too.

To have Blackbird start whenever you log in (a systemd user service on Linux, a launchd agent on macOS):

```bash
blackbird service install
```

On a Linux machine nobody logs in to, also run `sudo loginctl enable-linger $USER` so the service runs without a login.

## 3. Sign in and add a torrent

Open the address and sign in:

![The sign-in page](/shots/sign-in.png)

Drop a `.torrent` file on the list, or choose **Add torrent** and paste a magnet link:

![The Add torrent dialog](/shots/add-dialog.png)

It starts downloading into your downloads folder, and the list shows it live:

![The torrent list](/shots/torrent-list.png)

From here, the [torrent list](../console/) explains what you see, and [Settings](../console/settings) covers speed limits, the queue and the rest.
