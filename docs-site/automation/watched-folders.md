# Watched folders

Settings › Directories › **Watched folders** adds every `.torrent` and `.magnet` file dropped into a folder on the server, for example a folder your other programs or a network share write to.

For each folder you can set where its torrents download, a label and tags, whether they start, and whether a file is **deleted** after it's added or moved into the folder's `.added` subfolder (the default).

- The server checks every 10 seconds, skipping hidden files and files changed in the last 2 seconds (still being written).
- Folders must be inside a download root and are created if missing.
- Files it can't use (not a torrent, unreadable, larger than 10 MiB, a link leading outside the roots) and duplicates are reported once each in the event log.
