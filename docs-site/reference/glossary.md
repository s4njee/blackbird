# Glossary

| Term | Means |
|---|---|
| rtorrent | The BitTorrent engine Blackbird controls ([rakshasa/rtorrent](https://github.com/rakshasa/rtorrent)) |
| Managed rtorrent | The rtorrent Blackbird starts and stops itself |
| Download root | A folder Blackbird may move or delete data in |
| Label | A torrent's one category (rtorrent's `d.custom1`), also qBittorrent's "category" |
| Tag | Any number of free words on a torrent |
| Ratio | Uploaded ÷ downloaded |
| Seed / Seeding | Sharing a complete torrent |
| Peer | Another client in the swarm |
| Swarm | Everyone sharing one torrent |
| Tracker | A server that tells clients about each other |
| DHT, PeX | Ways to find peers without a tracker |
| Magnet link | A link that identifies a torrent by its hash; the details come from peers |
| Hash check | rtorrent verifying data on disk against the torrent |
| SCGI | The protocol rtorrent's RPC speaks over a socket |
