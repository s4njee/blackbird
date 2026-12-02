# The incomplete folder

Settings › Directories › **Keep incomplete downloads in** sends new downloads to one folder while they download, and moves each to its real destination when it finishes. It keeps half-finished files out of your library folders. Each label can have its own (Settings › Labels).

- It applies to torrents added without choosing a folder yourself. Their destination is the label's folder, else the default folder.
- The folder must be inside a download root.
- rtorrent makes the move when the download finishes, as for [move on complete](./move-on-complete), so it works even if Blackbird isn't running then.
- If a finished torrent is still in the incomplete folder five minutes later, its log has a warning with the reason, and you can use **Move data**.
