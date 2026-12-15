# The download queue

Enable **Download queue** in **Settings › Queue** and enter a **Max active downloads** value. With a limit of two, two ordinary downloads can run at once. The rest wait as **Queued** and the next one starts when a download finishes, is paused, or is removed. A torrent you add stopped or pause manually won't resume on its own.

| Setting | Means |
|---|---|
| Max active downloads | How many incomplete torrents can run at once, including ones checking files or fetching magnet metadata as they start (0: no limit) |
| Max active seeds | How many seed at once (0: no limit) |
| Don't count torrents slower than … for at least … | A torrent crawling below this speed stops counting toward the limits, so a stuck one doesn't hold up the queue |

Reorder the queue from the row menu (**Move to top**, **Move up**, **Move down**, **Move to bottom**); the **Queue #** column shows each position. **Force start** runs a torrent now, outside the queue.

Queue order is stored in rTorrent, so desktop and web see the same order after a restart. If both have queueing enabled, the first active owner keeps running the queue until it turns the queue off or its lease expires. For unattended use, enable it on the web server. It keeps scheduling even with every browser closed.

The download cap applies to ordinary Blackbird starts, including the qBittorrent-compatible API. **Force start** and the optional slow-torrent setting can exceed it, and starts made directly in rTorrent can bypass it. If only rTorrent is running, an [optional configuration](../reference/rtorrent#the-download-queue-without-blackbird) can advance already queued downloads. Use it separately from Blackbird's queue enforcement.
