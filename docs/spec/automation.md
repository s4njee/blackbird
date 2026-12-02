# Daemon-side automation

Rules that must work whichever client is running, or with none, live in rtorrent itself. Both clients read and write them the same way; this file is the contract. (E26.1's move-on-complete rule will join it.)

## Stop seeding at ratio (E26.2)

rtorrent's seeding ratio group stops torrents that have shared enough. The desktop shows it in Settings › Queue (Preferences › Transfers once E25.4 lands); the web console shows it in Settings › Queue.

### Keys

| Key | rtorrent | Console | Meaning |
|---|---|---|---|
| `rstorrent.ratio.enabled` | a daemon variable (`method.insert … value`), 0 or 1 | "Stop seeding at ratio" | Whether rstorrent turned the group's schedule on. rtorrent can't report the schedule, so this records it. A missing variable reads as off. |
| `group2.seeding.ratio.min` | percent, default 200 | "…once the ratio reaches", % | The ratio to reach, together with the upload threshold. |
| `group2.seeding.ratio.upload` | bytes, default 20 MiB | "…and it has uploaded", MiB | The least a torrent must have uploaded before the minimum ratio counts. |
| `group2.seeding.ratio.max` | percent, default 300; 0 = none | "Or once the ratio passes", % | Stops regardless of the upload threshold. |

Percent is rtorrent's unit: 200 % is a ratio of 2.0. Both clients show the same units.

### The rule

While the schedule is on, rtorrent checks every 60 seconds (`on_ratio=seeding` in `src/command_events.cc`, 0.15.7). Every torrent in the `seeding` view (started and complete) that is seeding and isn't ignoring commands is stopped when

    (uploaded ≥ upload threshold and uploaded × 100 ≥ bytes done × minimum)
    or (maximum > 0 and uploaded × 100 > bytes done × maximum)

where uploaded is the torrent's total upload (`d.up.total`) and bytes done its completed bytes. "Stopped" is the group's command, `d.try_close= ;d.ignore_commands.set=1`: the torrent is stopped and closed, and `d.ignore_commands` is set so the rule leaves it alone from then on. Starting it again keeps it seeding until someone clears `d.ignore_commands`; no rstorrent client changes that flag except E31.1's share limits, which document their own use of it.

The group works without any rstorrent client running. The schedule doesn't survive a daemon restart unless `.rtorrent.rc` enables it; both clients' rc snippets include the lines below.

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
