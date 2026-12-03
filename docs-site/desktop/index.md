# Connecting

The desktop app (`blackbird-desktop`, or `Blackbird.app` on macOS) connects to rtorrent directly. On first launch it opens the connection dialog:

- **Found on this machine** lists the rtorrent sockets it finds, Blackbird's own first. Pick one, or type an address: `unix:///path/rpc.socket`, `scgi://host:port` or `https://host/RPC2`.
- **No rtorrent running?** If the bundled rtorrent is installed, the dialog offers **Start Blackbird's rtorrent**: it starts the same rtorrent the web console runs, downloading to `~/Downloads`. It keeps running after you quit the app, and `blackbird serve` takes it over if you install the web console later.
- **Test connection** checks the address and shows rtorrent's version and torrent count.

Connections are saved as profiles in `~/.config/blackbird/desktop/config.toml`; passwords go to the system keyring, never the file. For an HTTPS rtorrent with a self-signed certificate, the dialog offers to trust exactly that certificate (its fingerprint is pinned).

For a remote rtorrent, set `download_roots` on its profile to allow moving and deleting data there.
