# Adding torrents

![The Add torrent dialog with magnet links, a destination, a label and tags](/shots/add-dialog.png)

Open **Add torrent** (Ctrl+U for magnet links, Ctrl+O for files), drop `.torrent` files anywhere on the list, or paste a magnet link.

- **Magnet / URL**: one magnet link or `http(s)` link to a `.torrent` per line. Lines that aren't links are marked so you can fix them.
- **.torrent file**: choose one or more files.
- **Destination**: the folder to download into. It starts at the label's folder if the label has one, else rtorrent's default folder (Settings › Directories).
- **Label** and **Tags**: set them now rather than later.
- **Start immediately**: off adds the torrent stopped.
- **Skip hash check**: for data you already have in the destination; rtorrent then treats it as complete without verifying it.

After adding, each item shows whether it went in. A magnet link without a tracker needs DHT on (Settings › Connection), or rtorrent can't find peers for it.

With an incomplete folder set (Settings › Directories), torrents download there and move to their destination when they finish; see [The incomplete folder](../automation/incomplete-folder). [Watched folders](../automation/watched-folders) add torrents dropped into a folder on the server.
