# Using your own rtorrent

If you already run rtorrent 0.15, Blackbird can use it instead of starting its own. Add its address to `config.toml`:

```toml
[daemon]
url = "unix:///home/you/.local/share/rtorrent/rpc.socket"
```

With a `[daemon] url`, Blackbird doesn't start an rtorrent of its own.

## Where rtorrent listens

rtorrent answers on an RPC socket that you open in its config (`~/.rtorrent.rc`):

| rtorrent setting | Blackbird `url` | Use it when |
|---|---|---|
| `network.scgi.open_local = /path/rpc.socket` | `unix:///path/rpc.socket` | rtorrent runs on the same machine (recommended) |
| `network.scgi.open_port = 127.0.0.1:5000` | `scgi://127.0.0.1:5000` | the same machine, without a socket file. Never bind it to another address: it has no password |
| a web server in front of the socket | `https://host/RPC2` | rtorrent runs on another machine |

The socket must be readable and writable by the user Blackbird runs as, and by nobody else: anyone who can reach rtorrent's RPC can run commands on that machine.

## On another machine

Put a web server with TLS and a password in front of rtorrent's socket (nginx's `scgi_pass`, for example), then:

```toml
download_roots = ["/srv/torrents"]

[daemon]
url = "https://seedbox.example/RPC2"
username = "blackbird"
password_env = "SEEDBOX_PASSWORD"
```

`download_roots` names the folders, as that machine sees them, where Blackbird may move or delete data. Without it, moving and deleting data are turned off, since Blackbird can't see those files. Every setting is in the [config.toml reference](../reference/config#daemon).

The desktop app connects the same way: its first-run dialog lists the sockets it finds and accepts any of these addresses.
