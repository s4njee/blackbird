# Connecting

The desktop app (`blackbird-desktop`, or `Blackbird.app` on macOS) connects to rtorrent directly.

## Blackbird's own rtorrent

On first launch, when it carries rtorrent (the AppImage, `Blackbird.app` and the release archives do) and finds no other rtorrent on this machine, the app starts its own and connects to it, with no questions: it is **This computer** under **Servers**, and downloads go to `~/Downloads`. Its settings, session and log are in `~/.local/state/blackbird/rtorrent`, the same rtorrent `blackbird serve` runs, so the web console and the desktop app can share it.

- **It keeps running.** If rtorrent stops (after a reboot, or a crash), the app starts it again, at launch or as soon as the connection drops, and says so.
- **The port.** It listens for peers on 51413. When another program already uses that port (often another BitTorrent client), it picks a free one, keeps it for next time (in the `port` file there) and tells you which; forward that one on your router for the best speeds.
- **From an AppImage**, it runs a copy of the bundled rtorrent kept in that folder, because rtorrent keeps seeding after the app quits and the AppImage's files go away when it does.

If another rtorrent is found on this machine, or Blackbird has no rtorrent of its own (a build without it), the first launch opens the Connect sheet instead.

## Another rtorrent

To use a seedbox, another computer, or an rtorrent of your own, choose **Connect to another rtorrent…** in the toolbar's **⋯** menu. To change the current connection, click it in the status bar, or choose **Connection…**. Give the connection a name and pick how to reach rtorrent:

- **SCGI over SSH**: the SSH host (`user@host`, and the port if it isn't 22), the path of rtorrent's socket on that machine, and which key to use (your SSH setup's choice, or one of the keys your SSH agent holds). See [Over SSH](#over-ssh).
- **SCGI / TCP**: the host and port rtorrent listens on (`network.scgi.open_port`).
- **Unix socket**: the socket's path. **Found on this machine** lists the rtorrent sockets it finds, Blackbird's own first.
- **HTTP XML-RPC**: an HTTPS (or HTTP) front end's URL, such as `https://host/RPC2`, with its user and password.

Then:

- **Connect at launch** keeps this server connected beside the default one ([several servers](#several-servers)).
- **Save credentials in the keyring** remembers the HTTP password in the system keyring (never in the config file).
- **Map remote paths to a local mount**: when a remote rtorrent's folders are mounted here (NFS, SMB, sshfs), add each folder as rtorrent sees it and where it is mounted. Open folder, Show in folder, Open file and deleting data (to the trash) then work on that server's torrents.
- **No rtorrent running?** If the bundled rtorrent is installed, the dialog offers **Start Blackbird's rtorrent**: it starts the same rtorrent the web console runs, downloading to `~/Downloads`. It keeps running after you quit the app, and `blackbird serve` takes it over if you install the web console later.
- **Test connection** checks it and shows how it connected, rtorrent's and libtorrent's versions, the round-trip time and the torrent count, or what went wrong.

Connections are saved as profiles in `~/.config/blackbird/desktop/config.toml`; passwords go to the system keyring, never the file. For an HTTPS rtorrent with a self-signed certificate, the dialog offers to trust exactly that certificate (its fingerprint is pinned).

For a remote rtorrent, set `download_roots` on its profile to allow moving and deleting data there.

## Several servers

The desktop app can stay connected to more than one rtorrent, for example a seedbox and a home server. Tick **Connect at launch** on a connection (`connect_at_launch = true` in its `[[profile]]`) and it connects when the app starts, beside the default one. Each connected server is listed under **Servers** in the source list with its torrent count, or "offline" while it can't be reached; click one to switch the table, toolbar and status bar to it. Servers in the background are polled lightly (their rates and active torrents every 10 seconds, the full list every 2 minutes) and catch up as soon as you switch to them.

## Over SSH

For rtorrent on a seedbox or another computer you can log in to, connect over SSH instead of opening a port: `ssh://user@host/path/to/rpc.socket` (add `:port` after the host if SSH isn't on 22). The address is the path of rtorrent's socket on that machine, from its `network.scgi.open_local` setting.

The app runs your own `ssh` to forward the socket, so it uses your SSH agent, keys and `~/.ssh/config` (host aliases and jump hosts work). It never asks for passwords or accepts host keys itself:

- **Host key unknown or changed**: connect once with `ssh user@host` in a terminal and check the key; for a key that changed on purpose, remove the old one with `ssh-keygen -R host` first.
- **Login refused**: add your key to the agent (`ssh-add`) or name it in `~/.ssh/config`. A key with a passphrase has to be in the agent.
- **Couldn't open the socket**: check that rtorrent is running there with that socket path, and that the server's sshd allows `AllowStreamLocalForwarding` (OpenSSH's default).

If the connection drops, the app reconnects on its own. The status bar shows "SCGI over SSH" and the round-trip time.

