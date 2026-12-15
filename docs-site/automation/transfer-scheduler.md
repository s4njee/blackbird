# Transfer scheduler

Open **Settings → Schedule** on web or desktop. To allow only seeding during work hours, select Monday through Friday, start at **09:00**, end at **17:00**, and choose **Seeding only**. Click **Apply mode to range** once, then enable and save the schedule. The web grid also lets you drag across a block of days and hours to fill in the selection. Applying a range edits the draft, not the daemon.

The end is exclusive. Enter **24:00** for the end of a day. An end before the start crosses midnight, so Sunday **22:00–02:00** includes early Monday. Overlapping edits use the most recently applied mode. The time zone is an IANA name such as `America/Chicago`. Local hours that repeat during daylight saving use the same mode both times, and skipped hours do not run.

| Mode | What it does |
| --- | --- |
| Existing schedule | Leaves the previous alternative bandwidth schedule in charge. Unassigned hours use this mode. |
| Normal | Allows transfers under their normal rate limits. |
| Alternative limits | Uses the alternative caps from Bandwidth settings. |
| Named rate profiles | Uses one of three configurable download and upload caps. Zero means unlimited. |
| Seeding only | Holds incomplete transfers, including new download starts, while allowing seeds. Current rate caps stay in effect. |
| Pause all | Holds both downloads and seeds. Current rate caps stay in effect. |

Blackbird tracks schedule-held torrents separately from manually paused torrents. On reopening, it returns held work to the [download queue](queue.md) if one is in use. Stopping or pausing a torrent in Blackbird cancels its automatic resume. To reopen a window early, change its mode or disable the weekly schedule.

The web scheduler runs on the server without an open browser. The desktop scheduler runs while the app is running and connected to the configured rTorrent server. Enable scheduling in one place per daemon, preferably where the queue is managed. Do not leave a ruTorrent or `.rtorrent.rc` scheduler running against the same daemon. The CLI has no schedule editor.
