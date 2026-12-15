# Traffic and Torrent History

On web, open **Statistics** from the status bar and choose **Traffic** or **Torrent History**. On desktop, open **Settings → Activity** for the selected server. There are no CLI controls.

## Traffic

Traffic uses rTorrent’s cumulative counters to show downloaded and uploaded bytes by **day**, **month**, or **year**. Date ranges are inclusive UTC calendar periods. The live one-hour chart is separate.

- **Daemon totals** come directly from rTorrent’s global counters. They are not computed by summing torrent activity.
- **By tracker** and **By label** are estimates based on torrent counters. Each torrent is attributed to one primary tracker host, or **Unknown** if no host is available. Blackbird keeps only the host, not tracker URLs, passkeys, or port numbers. Attribution uses the label and tracker observed at the end of each sample, so later edits do not rewrite earlier totals.
- Collection runs about every 30 seconds while connected and after observed lifecycle changes. A successful cumulative reading can bridge a short missed poll. A gap longer than two minutes, a daemon restart, or a reset counter starts a new baseline. Blackbird does not backfill gaps with zeroes. Traffic spanning UTC midnight is split proportionally by elapsed time.
- Daily buckets are kept for up to 400 days, monthly buckets for 60 months, and yearly buckets for 10 years. There are no retained raw samples. Very high-cardinality label or tracker buckets are combined under **Other (bucket limit)**. CSV exports use exact byte counts.

The web server collects without a browser open. The desktop app keeps a separate ledger for each configured daemon and collects while running and connected. Web and desktop ledgers are independent measurements. Do not add their totals together for the same daemon.

## Torrent History

Search observed **Added**, **Completed**, and **Removed** events by torrent name or hash, or filter by event, label, or primary tracker. **Open torrent** appears when the torrent is still in the live library. Removing a torrent does not remove its historical activity.

The first inventory is a baseline, not a backfill. Dates indicate when a change was observed. Events that happened before collection began, or entirely between observations, may not appear. Completion is recorded once per observed torrent lifetime. The most recent 10,000 events are retained for up to two years. CSV exports include all retained records matching the current filters.
