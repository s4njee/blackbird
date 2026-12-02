# Why isn't this downloading?

The Why? tab (plan E30) explains, in plain sentences, what is holding a torrent back and offers the fix. The rules below are shared: `web/internal/diagnose` implements them, and [why-cases.json](why-cases.json) holds the golden cases, wording included. After an intended change, run `go test ./internal/diagnose -run TestGoldenCases -update` in `web/` and review the diff.

## Answers

Each answer has a **code**, a **severity**, a **message** and an optional **action** (the fix the console offers). Severities, most important first:

| Severity | Meaning |
|---|---|
| `blocking` | The torrent can't download until this changes. |
| `warning` | It can download, but something is slowing or starving it. |
| `info` | Worth knowing; not a problem, or a deliberate state. |
| `ok` | Nothing is wrong. Shown only when no other answer applies. |

The list is ordered by severity, and by rule order within a severity. There is always at least one answer.

| Action | The console offers |
|---|---|
| `start` | Start |
| `force_start` | Force start (skips the queue) |
| `recheck` | Force recheck |
| `trackers` | Open the Trackers tab |
| `bandwidth` | Open Settings › Bandwidth |
| `files` | Open the Files tab |
| `move` | Move data |

## Inputs

The rules read the torrent's live row (status per [status.md](status.md), started, open, paused-by-us and external-pause flags, the queued tag and queue position, the daemon message, size and completed bytes, rates, ETA, connected seeds and peers, swarm seeds and peers, and whether every tracker is failing), the daemon's global download rate and limit, whether the alternative limits are on and whether the schedule turned them on, the queue settings, `d.free_diskspace` with a low-space threshold (100 MiB by default), and, when read, how many of the torrent's files are set to Skip. Unknown values (null) silence the rules that need them.

## Rules, in order

**Checking.** While the status is Checking, this is the only answer: `checking`, info, no action. "rtorrent is checking the data on disk (42% done)." (without the percentage when unknown).

**The state rule.** The first of these that applies:

| Code | When | Severity, action | Message |
|---|---|---|---|
| `files_missing` | The message is one of rtorrent's two hash-check messages: "Download registered as completed, but hash check returned unfinished chunks." or "Hash check on download completion found bad chunks." | blocking, `recheck` | Files are missing or damaged: pieces rtorrent had are no longer on disk. Restore the files, then recheck. |
| `disk_full` | The message is "Low diskspace." | blocking, `move` | rtorrent closed it because the disk is nearly full. Free some space or move the data, then start it. |
| `disk_full` | Started, not open, no message, and free space below the threshold. A full disk never reaches `d.message` ([W-S6](../field-mapping.md#wave-1-capability-audit-w-s6)). | blocking, `move` | Probably out of disk space: only 50.0 MiB is free. Free some space or move the data, then start it. |
| `error` | Any other message that isn't tracker trouble | blocking, `start` | rtorrent reports an error: *message* |
| `share_limit` | A share limit stopped it (E31) | info | Stopped because it reached its share limit: *which limit*. |
| `queued` | Queued | blocking, `force_start` | Waiting in the queue at position 4; 3 may download at once. Force start skips the queue. (position and limit only when known) |
| `stopped_unexpectedly` | The external-pause flag (started, paused, not by rstorrent) | blocking, `start` | rtorrent stopped it without saying why, which usually means a storage problem such as a full disk or missing permissions. Check rtorrent's log, then start it. |
| `stopped` | Not started and complete | info, `start` | Finished and stopped, so it isn't seeding. Start it to seed. |
| `stopped` | Not started | blocking, `start` | Stopped. Start it to download. |
| `paused` | Paused | blocking, `start` | Paused. Start it to continue. |

**Downloading rules.** When the torrent is started and incomplete with status Downloading, Stalled, Fetching metadata or Errored (tracker trouble), and no blocking answer came from the state rule, each of these that applies:

| Code | When | Severity, action | Message |
|---|---|---|---|
| `all_skipped` | Every file is set to Skip | blocking, `files` | Every file is set to Skip, so there is nothing to download. |
| `metadata` | Size is zero (a magnet without metadata) | warning | Waiting for the torrent's details (metadata) from the 3 connected peers. / … from peers, and no peers are connected yet. |
| `trackers_failing` | Every tracker is failing | warning, `trackers` | Every tracker is failing, so new peers can only come from DHT and peer exchange. |
| `no_peers` | Metadata known, no seeds or peers connected | warning, `trackers` | No peers are connected; the trackers report 12 seeds and 40 peers in the swarm. |
| `no_seeds` | Metadata known, peers but no seeds connected, nothing arriving | warning | Connected to 7 peers, but none of them has a complete copy; the trackers report no seeds and 9 peers in the swarm. |
| `speed_limit` | A download limit is set and the global rate is at 90% of it or more | warning, `bandwidth` | The global download limit of 1.00 MiB/s is in use, which caps every torrent. / The alternative download limit … The schedule switched it on. |
| `stalled` | Status Stalled and none of the above | warning | No data has arrived for over a minute, though peers are connected. |

The swarm note after `no_peers` and `no_seeds` appears only when both swarm counts are known; "nobody else in the swarm" when both are zero.

**All clear.** When nothing blocking, warning or info applies:

| Code | When | Message |
|---|---|---|
| `downloading` | Downloading with data arriving | Downloading at 5.00 MiB/s; about 9m 32s left. (ETA when known) |
| `downloading` | Downloading, nothing arriving yet | Downloading; waiting for data from peers. |
| `seeding` | Uploading | Finished and seeding at 150 KiB/s. |
| `seeding` | Otherwise | Finished and seeding; nobody is downloading from it right now. |

Sizes and times use the console's formats: binary units with three significant digits, and durations like "4m 12s", "5h 03m", "2d 04h".
