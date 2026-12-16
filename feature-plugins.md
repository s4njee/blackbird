# ruTorrent plugin parity for Blackbird

Reproduce the workflows people rely on in ruTorrent as built-in features of the Blackbird web console and desktop app, with no CLI controls. Keep stock rTorrent and let the web server run automation with no browser open. This is a feature proposal, not a PHP plugin loader or a release commitment. See the [general feature proposal](feature-blackbird.md) and [backlog](backlog.md) for adjacent work.

| Workflow | ruTorrent reference | Blackbird today | Main gap |
| --- | --- | --- | --- |
| AutoExtract | [`unpack`](https://github.com/Novik/ruTorrent/wiki/PluginUnpack) | [Automatic and manual ZIP/RAR extraction on web and desktop](docs-site/automation/autoextract.md) | Integrate tool and storage checks into future Diagnostics |
| Watch folders | [`autotools`](https://github.com/Novik/ruTorrent/wiki/PluginAutotools) | Multiple configured folders, destinations, labels and tags | Optional recursive routing and per-folder import history |
| Scheduler | [`scheduler`](https://github.com/Novik/ruTorrent/wiki/PluginScheduler) | Weekly normal/alternative bandwidth switch | Weekly grid, multiple profiles, seeding-only and pause-all windows |
| System log | [`log_history`](https://github.com/Novik/ruTorrent/blob/master/plugins/log_history/plugin.info) | [Source-labelled, searchable journal on web and desktop](docs-site/console/system-log.md) | Host output is available only for recognized managed rTorrent installations |
| Diagnostics | [ruTorrent environment checker](https://github.com/Novik/ruTorrent/blob/master/README.md) | [Read-only installation checks and redacted reports](docs-site/console/diagnostics.md) | External port checks require a configured checker on the web server |
| Statistics | [`trafic`](https://github.com/Novik/ruTorrent/wiki/PluginTrafic) and [`history`](https://github.com/Novik/ruTorrent/blob/master/plugins/history/plugin.info) | [Persistent UTC totals, estimated tracker/label breakdowns, and lifecycle history](docs-site/console/activity.md) | Offline intervals and activity not observed by Blackbird cannot be reconstructed |
| RSS | `rss` | [RSS and Atom subscriptions with ordered download rules, preview and import history](docs-site/automation/rss.md) | Subscriptions are configured separately on web and desktop |
| MediaInfo | `mediainfo` | [On-demand container and stream metadata from the Files tab](docs-site/console/detail.md#inspect-a-media-file) | Requires readable torrent data and `ffprobe` on the inspecting host |
| Disk space | `diskspace` | [Free-space warnings with percentage and GiB thresholds](docs-site/automation/disk-space.md) | The monitoring host must be able to see the download storage |

## AutoExtract

**Match.** ruTorrent's `unpack` supports manual and automatic ZIP/RAR extraction and can group outputs by torrent label and name. In Blackbird, start with **Extract now** on the torrent and Files menus, plus an opt-in **Extract on completion** rule that can be limited to selected labels. Let users select an output root and optionally group results by label and torrent. Support split RAR sets as one job. Show progress, errors and Retry separately from download status. [ruTorrent Unpack](https://github.com/Novik/ruTorrent/wiki/PluginUnpack)

**Build.** Use the [automation runner](web/internal/automation/runner.go) to propose a job and a bounded worker to run it. If there is a final move pending, wait for its confirmed destination before opening archives. Extract into staging, validate output paths, and publish only when the job succeeds. Leave the original payload intact for seeding and never silently overwrite an existing output. Check input/output access and extractor availability in Diagnostics. Skip completed torrents that predate the rule unless the user explicitly requests a backfill.

**Done when.** ZIP and split RAR jobs work with the browser closed, a restart doesn't publish the same output twice, and a missing volume or failed move leaves a visible, retryable job. Original files still hash-check for seeding.

## Watch folders and AutoTools

**Implemented on web and desktop.** The existing importers now support recursive rules, route preview, AutoLabel, an optional completion destination, and persistent import history.

**Keep.** Blackbird already imports `.torrent` and `.magnet` files from multiple folders, with a destination, label, tags, start state, and a delete-or-`.added` policy. It skips files still being written. Extend this importer instead of creating a second watcher. [Blackbird watched folders](docs-site/automation/watched-folders.md)

**Match.** Add opt-in recursive watching that maps the relative drop path to a relative destination. For example, `incoming/TV/Series/item.torrent` can land under `downloads/TV/Series/`. Offer a preview with the resulting destination and label before enabling a rule. Apply a suggested label only when no explicit label was supplied. Reuse the existing [move-on-complete workflow](docs/spec/automation.md) to preserve the selected relative layout when configured. Don't imitate ruTorrent's overwrite behavior. [ruTorrent AutoTools](https://github.com/Novik/ruTorrent/wiki/PluginAutotools)

**Done when.** Nested drops, explicit overrides, duplicates, partially written files and missing mounts all have predictable outcomes and a reason in the import history. Overlapping roots don't import a file twice. Processed folders are excluded from discovery. A start-on-add import enters Blackbird's existing queue rather than bypassing its cap. [Blackbird queue guide](docs-site/automation/queue.md)

## Transfer scheduler

**Implemented on web and desktop.** Select a start and end time and one or more weekdays to apply a transfer mode in one step. The web grid also supports dragging a range. The new schedule preserves the old bandwidth schedule in unassigned hours and adds three editable named rate profiles. [Transfer scheduler guide](docs-site/automation/transfer-scheduler.md)

**Match.** ruTorrent's weekly grid has normal/unlimited, stop-all, seeding-only and three limited profiles. Add a weekly grid with Normal, named rate profiles, Seeding only and Pause all. Preserve Blackbird's existing alternative-speed schedule as a named profile when upgrading. Show the active mode, the next change and its configured time zone. A zero speed limit is unlimited, not paused. [ruTorrent Scheduler](https://github.com/Novik/ruTorrent/wiki/PluginScheduler) · [Blackbird schedule code](web/internal/settings/schedule.go)

**Build.** Treat schedule holds separately from manual pauses and queue waits. Seeding only holds incomplete work but lets seeds continue under their configured limits. Pause all holds both. Hold new ordinary starts as well as existing transfers during a closed window. On reopen, send only schedule-held work back through queue admission. Apply the current window at startup and daemon reconnect, and define manual overrides to last until the next scheduled transition. Pause all should remain effective for scheduled Blackbird work until the operator overrides the schedule itself.

**Done when.** The schedule applies without a browser, survives a restart mid-window and handles an overnight window, daylight-saving changes and a reconnect. Reopening never resumes a manually paused torrent or briefly starts more ordinary downloads than the cap permits.

## System log

**Implemented on web and desktop.** A bounded, retained journal combines source-labelled RPC, audit, service and automation records with a tail of known managed rTorrent output. It has filters, following, and redacted sharing. [System Log guide](docs-site/console/system-log.md)

**Match.** `log_history` brings recent Log tab messages back after startup. Blackbird should give operators a **System Log** across server startup and reconnects, daemon events, automation and job failures, and relevant audit events. Keep it distinct from both the selected torrent's log and the historical list of removed torrents. [ruTorrent log history](https://github.com/Novik/ruTorrent/blob/master/plugins/log_history/plugin.info) · [Blackbird log sources](docs-site/running/troubleshooting.md)

**Build.** Extend the [event log](web/internal/engine/eventlog.go) with source and severity filters, keyword search, a recent range, live follow and bounded server retention. Link entries to a torrent or job where possible. Collect structured Blackbird events first, then include managed rTorrent messages from its known log source. For an external daemon, show which RPC events are available and say when its host log is not configured. An administrator should be able to export a bounded, redacted view without exposing tracker credentials or account secrets. Clearing a view should not erase the audit trail.

**Done when.** Without opening a terminal, an operator can trace a failed watch import or extraction to its cause after a page reload or server restart, and tell whether a message came from Blackbird or rTorrent.

## Diagnostics

**Implemented on web and desktop.** Installation checks cover RPC, storage, watch folders, extraction tools, queue ownership, schedule state, daemon hooks, and port evidence. Reports have a redacted preview. The web console can run an explicitly requested check through its configured external port checker. [Diagnostics guide](docs-site/console/diagnostics.md)

**Match.** ruTorrent's environment checker verifies runtime dependencies and whether rTorrent handlers are registered. Give Blackbird a read-only **Diagnostics** page that explains its own capabilities rather than checking for PHP plugins. Keep **Why?** for torrent-specific questions and use Diagnostics for installation-wide problems. [ruTorrent environment checker](https://github.com/Novik/ruTorrent/blob/master/README.md) · [Blackbird troubleshooting](docs-site/running/troubleshooting.md)

**Build.** Reuse existing config, readiness and port checks. Group results into daemon connection and RPC mode, local/shared filesystem access, watched folders, extractor availability, queue owner, schedule state, and event-handler readiness for features that use daemon hooks. Each result should show Pass, Warning, Failure or Unavailable with evidence and a concrete next step. Distinguish a remote daemon we can reach over RPC from a filesystem the server can actually read. Keep external port tests opt-in and offer a redacted report preview.

**Done when.** Wrong socket paths, refused RPC, missing or unmapped storage, unavailable ZIP/RAR support and missing daemon hooks are reported as different problems. An RPC-only remote daemon can still pass its connection check while file operations are shown as unavailable.

## Statistics and torrent history

**Implemented on web and desktop.** Persistent counters produce independent daemon totals and estimated label/tracker breakdowns. Torrent History retains observed lifecycle events after removal. Both views export CSV. [Activity guide](docs-site/console/activity.md)

**Match.** `trafic` shows traffic over calendar periods and groups it by tracker. `history` is a separate record of torrents, not a graph of bandwidth or a system log. Keep Blackbird's live [Statistics page](docs-site/console/statistics.md) and add **Traffic** for persisted upload/download totals by day, month and year. Add an independent **Torrent History** view for added, completed and removed events, with dates, label and a link to the live torrent when it still exists. [ruTorrent Trafic](https://github.com/Novik/ruTorrent/wiki/PluginTrafic) · [ruTorrent History](https://github.com/Novik/ruTorrent/blob/master/plugins/history/plugin.info)

**Build.** Sample cumulative counters and persist deltas and checkpoints. A counter reset or a missing poll shouldn't create negative usage, a spike or a fabricated zero. Keep global totals independent of tracker attribution. For the first tracker view, assign each torrent's delta to one normalized primary tracker host, or to Unknown, and label it as an estimate. Torrent byte counters don't say how much each tracker actually credited. Record label and tracker attribution when the delta is sampled so later edits don't rewrite history. Support CSV export and retain aggregate buckets longer than individual samples.

**Done when.** A server or daemon restart doesn't inflate totals. Changing labels, adding several tracker URLs or removing a torrent doesn't double count or remove prior traffic. The live hour chart continues to work independently of the new storage.

## RSS subscriptions

**Implemented on web and desktop.** Subscribe to RSS or Atom feeds, preview title rules, and import matches as `.torrent` files or magnets. Rules can set a destination, label, tags and start state. New subscriptions skip existing entries by default. Persistent deduplication and recent activity make repeated polling observable, and starts enter the existing download queue and scheduler. [RSS guide](docs-site/automation/rss.md)

## MediaInfo

**Implemented on web and desktop.** Inspect one completed file from the Files tab and copy its container, video, audio and subtitle details. The process reads the selected file in place through a local descriptor. It does not take a path from the browser or follow playlist URLs. [MediaInfo guide](docs-site/console/detail.md#inspect-a-media-file)

## Disk space warnings

**Implemented on web and desktop.** Monitor automatic download paths and optional additional folders, warn once per low-space episode per filesystem, and log recoveries. Unreadable folders show as unavailable. Warnings don't change transfer state. [Disk space guide](docs-site/automation/disk-space.md)

## Build order and migration

1. **System Log and Diagnostics first.** Give the operator useful outcomes and a way to inspect them before adding more unattended jobs.
2. **AutoExtract and Watch Folders next.** Ship one complete import-to-extraction flow that preserves seeding and can be debugged through the new log.
3. **Transfer Scheduler next.** Add policy on top of the existing queue and rate controls. Don't create a second queue.
4. **Persistent Traffic and Torrent History after that.** Validate accounting through resets and removals before adding long-range dashboards.
5. **RSS subscriptions.** Reuse ordinary torrent placement and queue admission for remotely sourced matches.
6. **MediaInfo.** Reuse the existing file access checks, adding a read-only report for a single selected file.
7. **Disk space warnings.** Monitor download filesystems independently of torrent state and avoid repeating alerts while a filesystem remains low.

For each migrated workflow, turn off the equivalent ruTorrent job or standalone `.rtorrent.rc` hook once Blackbird takes ownership, so two processes don't act on the same files or schedules. Export/import of Blackbird rules can follow once their shape is stable. Do not execute imported PHP or shell configuration. With RPC-only remote rTorrent, queueing, scheduling and observable statistics can still work, while archive and watch operations need accessible storage.

Later candidates include extending existing share limits toward `ratio`/`seedingtime` parity. Track those as separate workflows rather than growing a plugin framework. [Backlog](backlog.md)
