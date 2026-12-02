# Sonarr, Radarr and others

Blackbird can stand in for qBittorrent, so Sonarr, Radarr, Lidarr, Readarr, Prowlarr and other tools that support qBittorrent can send it downloads.

1. Turn the API on in `config.toml` and restart Blackbird:

   ```toml
   [qbittorrent]
   enabled = true
   ```

2. In Sonarr or Radarr, add a **qBittorrent** download client: Blackbird's host and port, a Blackbird user name and password (create a user just for it with `blackbird user add sonarr`), and a category such as `tv-sonarr`. The connection test must pass.

Categories become Blackbird **labels**, so the app's downloads are easy to find, and a label's folder decides where they go. When the app removes a download "from the client", Blackbird removes the torrent and deletes its data inside the download roots.

What works and what doesn't, and the small differences from qBittorrent, are listed in the [qBittorrent API reference](../reference/qbittorrent). It was tested with Sonarr 4 and Radarr 7.
