# Watch Folders and AutoTools

Open **Settings → Directories → Watched folders** on the web, or **Settings → Transfers → Watch Folders and AutoTools** on desktop. Drop a `.torrent` or `.magnet` file into a saved watch folder to add it to rTorrent. A magnet file holds a magnet link on its first nonblank line.

- The web server watches folders inside its download roots, even if the browser is closed. Desktop watches local folders while the app runs and sends the descriptor to the rule's selected server. Desktop destination paths are as seen by rTorrent, which may be on another machine.
- Set a destination, an explicit label, tags, and whether new torrents should start. Started imports go through the normal download queue.
- To import nested files, enable **Watch subfolders**. **Mirror subfolder paths** routes `TV/Series/episode.torrent` to `TV/Series/` under the download destination. An optional completion destination uses the same layout when rTorrent moves the completed data. **Use the subfolder path as the label** gives that example the label `TV/Series` unless an explicit label is set.
- **Preview routing** lets you try an example relative path before saving. It does not touch files or add a torrent. If two rules overlap, the inner rule owns its subtree.
- A confirmed drop is filed under the watch root's `.added` directory, retaining any subfolder layout and never overwriting an existing entry. You can opt to delete confirmed drops on the web or move them to Trash on desktop. Invalid files and imports that failed stay in place.
- Check **Import history** for added torrents, duplicates, unfinished writes, and failures. Hidden folders and files, including `.added`, are ignored.

Watch folders and AutoTools are not available in the CLI.
