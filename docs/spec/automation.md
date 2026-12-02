# Daemon-side automation

Rules that must work whichever client is running, or with none, live in rtorrent itself. Both clients read and write them the same way; this file is the contract.

## Stop seeding at ratio (E26.2)

rtorrent's seeding ratio group stops torrents that have shared enough. The desktop shows it in Settings › Queue (Preferences › Transfers once E25.4 lands); the web console shows it in Settings › Queue.

### Keys

| Key | rtorrent | Console | Meaning |
|---|---|---|---|
| `rstorrent.ratio.enabled` | a daemon variable (`method.insert … value`), 0 or 1 | "Stop seeding at ratio" | Whether Blackbird turned the group's schedule on. rtorrent can't report the schedule, so this records it. A missing variable reads as off. |
| `group2.seeding.ratio.min` | percent, default 200 | "…once the ratio reaches", % | The ratio to reach, together with the upload threshold. |
| `group2.seeding.ratio.upload` | bytes, default 20 MiB | "…and it has uploaded", MiB | The least a torrent must have uploaded before the minimum ratio counts. |
| `group2.seeding.ratio.max` | percent, default 300; 0 = none | "Or once the ratio passes", % | Stops regardless of the upload threshold. |

Percent is rtorrent's unit: 200 % is a ratio of 2.0. Both clients show the same units.

### The rule

While the schedule is on, rtorrent checks every 60 seconds (`on_ratio=seeding` in `src/command_events.cc`, 0.15.7). Every torrent in the `seeding` view (started and complete) that is seeding and isn't ignoring commands is stopped when

    (uploaded ≥ upload threshold and uploaded × 100 ≥ bytes done × minimum)
    or (maximum > 0 and uploaded × 100 > bytes done × maximum)

where uploaded is the torrent's total upload (`d.up.total`) and bytes done its completed bytes. "Stopped" is the group's command, `d.try_close= ;d.ignore_commands.set=1`: the torrent is stopped and closed, and `d.ignore_commands` is set so the rule leaves it alone from then on. Starting it again keeps it seeding until someone clears `d.ignore_commands`; no Blackbird client changes that flag except E31.1's share limits, which document their own use of it.

The group works without any Blackbird client running. The schedule doesn't survive a daemon restart unless `.rtorrent.rc` enables it; both clients' rc snippets include the lines below.

### Reading

One batch: `rstorrent.ratio.enabled ""` (a fault means off), `group2.seeding.ratio.min ""`, `group2.seeding.ratio.upload ""`, `group2.seeding.ratio.max ""`.

### Writing

- The three values: `group2.seeding.ratio.<name>.set "" <integer>`, bytes for the upload threshold.
- On or off: one `system.multicall` with, in order,
  1. `method.insert "" rstorrent.ratio.enabled value 0` (a fault means the variable already exists and is ignored),
  2. `group.seeding.ratio.enable ""` or `group.seeding.ratio.disable ""` (both are safe to repeat),
  3. `rstorrent.ratio.enabled.set "" 1` or `0`.

  Any fault in steps 2 or 3 fails the change.

### .rtorrent.rc

    group2.seeding.ratio.min.set = 200
    group2.seeding.ratio.upload.set = 20971520
    group2.seeding.ratio.max.set = 300
    method.insert = rstorrent.ratio.enabled, value, 1
    group.seeding.ratio.enable =

When the rule is off, the last two lines are left out.

## Move on complete (E26.1)

rtorrent moves a finished download's data to a folder built from a template such as `/downloads/completed/{label}`, where `{label}` is the torrent's label (`d.custom1`). The desktop shows it in Settings › Downloads ("Move finished downloads to"); the web console in Settings › Directories ("Move completed to"). An empty template moves nothing.

### How it runs

The rule is a set of daemon methods named `rstorrent.move.v1.*`, plus two handlers keyed `rstorrent_move`. Their exact text is in [move-rule.txt](move-rule.txt), which both clients' tests compare against; [move-rule.rc](move-rule.rc) is the `.rtorrent.rc` form for a sample template. rtorrent can't redefine a method once inserted (`method.erase` removes the command but the name stays taken), so the bodies never change at runtime: the template lives in three variables, and a later revision of the rule gets new method names (`v2`).

| Variable | Meaning |
|---|---|
| `rstorrent.move.v1.prefix` | The template up to `{label}`, or all of it; empty means no template |
| `rstorrent.move.v1.suffix` | The template after `{label}` |
| `rstorrent.move.v1.label` | 1 when the template contains `{label}` |

Per torrent:

| Custom field | Meaning |
|---|---|
| `rstorrent.move_to` | A folder this torrent moves to instead of the template, once (set by E31.3's incomplete folder when the torrent is added). Cleared when the move is tried. |
| `rstorrent.moved` | The folder of the last move. |
| `rstorrent.move_error` | The folder of a move that failed; cleared by the next success. |
| `rstorrent.move_dir` | Scratch space for the rule. |

**When.** `event.download.finished` (a download completes; rtorrent 0.15.7 fires it only after downloading the last piece) runs the rule for every torrent. `event.download.hash_done` (any hash check, including the first one after adding a torrent whose data is already there) runs it only for torrents with `rstorrent.move_to`.

**What.** For a complete torrent with a target (its `move_to`, else the template), the rule stops and closes the torrent, then runs a small `sh` script with `execute.nothrow`. The script refuses a relative target, creates the folder, and moves the data (the file, or a multi-file torrent's folder) into it with `mv`, unless something of that name is already there. Then:

- **Success:** `d.directory.set` to the new folder; `rstorrent.moved` is set, `move_to` and `move_error` are cleared, and the session is saved (`d.save_full_session`) so a daemon restart keeps the new folder.
- **Failure:** nothing moves, `rstorrent.move_error` is set and `move_to` is cleared. Clearing it matters: the restart's hash check would otherwise run the rule again, forever.

Either way a torrent that was started is started again; a stopped one stays stopped. Moving only while the torrent is closed is required: rtorrent 0.15.7 refuses to change the directory of an open download once its files have moved.

**Installing.** A client installs the rule with the calls in `MoveInstall` (Go) and `move_rule::install` (Rust): `method.insert` for the variables and methods (an insert faults when the name exists already, which clients ignore), and `method.set_key` for the handlers. The web server checks every 30 seconds that the rule is there and installs it after a daemon restart; the desktop installs it when its setting is saved. Setting the template is three `.set` calls; reading it is the three getters, where a fault means the rule isn't installed and nothing moves.

**Restarts.** The rule lives in the running daemon. Both clients' `.rtorrent.rc` snippets include it, so it survives a restart without a client.

**Tested** against rtorrent 0.15.7 in `web/internal/settings/move_integration_test.go`: single- and multi-file torrents moving to their label folder and seeding on, a torrent added with `move_to` and complete data moving after its first check, a stopped torrent staying stopped, an existing destination left alone with the torrent seeding where it was, no template moving nothing, and the rc lines installed with `import`. The offline harness can't complete a download, so the test fires `event.download.finished` itself, which runs exactly the handlers rtorrent runs on completion.

## Incomplete folder (E31.3)

The web server can download new torrents into a separate folder and leave the move to rtorrent. Settings › Directories has "Keep incomplete downloads in" (a server setting, `rstorrent.incomplete_dir`, which must lie inside a download root); each label can have its own (`labelIncomplete` in the user's preferences, set in Settings › Labels). Empty means off.

A torrent added without a folder chosen by the user loads into the incomplete folder with `rstorrent.move_to` set to its final folder: the label's folder (`labelPaths`), else rtorrent's default directory. The rule above moves it when it finishes: `event.download.finished` for a download, or `event.download.hash_done` when its data is already complete on the first check. Torrents whose data is already where it belongs go straight there: a `.torrent` whose name the server can see in the final folder, or any torrent added with "skip hash check". A folder the user chose is used as it is, with no move.

The server remembers the torrents it sent through the incomplete folder (the `incomplete` automation rule). When one has finished and left the folder, the torrent's log says "rtorrent moved it to …". If one sits finished in the folder for five minutes, the log has a warning with `rstorrent.move_error`'s explanation, and the user can use Move data. The final location shows up once the engine's static poll sees the new folder.

Tested on rtorrent 0.15.7 by `web/internal/api/incomplete_integration_test.go`: data lands in the incomplete folder, the torrent is added with a label and no folder, rtorrent completes and moves it to the label's folder within a second, and the server logs the move.
