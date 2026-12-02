# The download queue

rtorrent starts everything you add at once. The download queue (Settings › Queue, off by default) limits how many torrents download and seed at the same time; the rest wait as **Queued** and start in order as others finish.

| Setting | Means |
|---|---|
| Max active downloads | How many download at once (0: no limit) |
| Max active seeds | How many seed at once (0: no limit) |
| Don't count torrents slower than … for at least … | A torrent crawling below this speed stops counting toward the limits, so a stuck one doesn't hold up the queue |

Reorder the queue from the row menu (**Move to top**, **Move up**, **Move down**, **Move to bottom**); the **Queue #** column shows each position. **Force start** runs a torrent now, outside the queue.

The queue's order is stored in rtorrent, so the desktop app and the web console share it, and it survives restarts. Only one client enforces it at a time; the other shows the same order. The queue acts only while Blackbird runs, since rtorrent has no queue of its own; [rtorrent configuration](../reference/rtorrent#the-download-queue-without-blackbird) has lines that let rtorrent start queued torrents by itself.
