# Share limits

Share limits stop or remove a torrent once it has seeded enough (plan E31, backlog B3.1). The web server enforces them through its automation runner (ADR-0013); the global ratio is rtorrent's own seeding ratio group ([automation.md](automation.md#stop-seeding-at-ratio-e262)), so it holds even when no rstorrent client is running.

## Limits

A limits object has four optional fields:

| Field | Meaning | Values |
|---|---|---|
| `ratio` | Uploaded ÷ completed bytes, as `d.ratio` reports it | a number from 0.01 to 1000, or -1 for no limit |
| `seedingMinutes` | Time since the torrent finished downloading | 1 to 5,256,000 (ten years), or -1 |
| `inactiveMinutes` | Time since the torrent last uploaded or downloaded anything while seeding | 1 to 5,256,000, or -1 |
| `action` | What happens when a limit is reached | `stop`, `remove` or `remove_data` |

A field that is missing is inherited; -1 means "no limit" at this level, even if a wider level sets one. Readers ignore fields they don't know and treat a value that fails these rules as missing.

## Levels

Each field is resolved on its own, from the most specific level that sets it:

1. **Torrent:** the JSON object in `d.custom=rstorrent.limits` (empty means unset; W-S6). Both clients read it; only the web server writes it today.
2. **Label:** limits per label, kept in the server's settings.
3. **Global:** the global ratio is rtorrent's seeding ratio group: when it's on, its rule applies (minimum ratio after the upload threshold, or past the maximum; see automation.md); when it's off, there is no global ratio. Global seeding and inactive minutes, and the global action, are server settings. The action defaults to `stop`.

A **minimum seeding time** (server setting, 0 = none) protects private-tracker obligations: no limit at any level acts on a torrent that has seeded for less than it.

## Which torrents

Limits act on torrents that are seeding: started and complete. A stopped torrent is left alone. Seeding time counts from `d.timestamp.finished`, or from when the torrent was added (`d.load_date`) when rtorrent has no finish time. Inactivity is tracked by the server (W-S6: rtorrent has no last-active time): it records the last time it saw a seeding torrent with any upload or download rate. A torrent it hasn't seen active since it started, or since the torrent started seeding, counts as active from then, so a server restart restarts the count (W-S6). The record stays in memory: persisting it would rewrite megabytes of state every few seconds at 50k torrents, to no benefit after a restart.

## Who enforces what

rtorrent's ratio group stops torrents past the global ratio every minute, by itself. Some torrents need more than it can do, so the server takes them over: it sets `d.ignore_commands=1`, which makes rtorrent's group skip them (as it does for a torrent the group already stopped), and enforces their ratio itself. The server takes over a seeding torrent, while the ratio group is on, when

- its ratio comes from the torrent or label level, or
- its action is `remove` or `remove_data` and its ratio is the global one, or
- a minimum seeding time is set and the torrent hasn't reached it.

The server remembers the torrents it took over and keeps enforcing their limits, including the global ratio rule; it never clears `d.ignore_commands`. If the server stops running, those torrents keep seeding until it returns. Seeding and inactivity limits are always enforced by the server.

## Actions

When a limit is reached, the effective action runs once:

- `stop`: stop and close, as the console's Stop does.
- `remove`: remove the torrent from rtorrent and keep its data.
- `remove_data`: remove the torrent and delete its data (into the trash folder when one is configured), with the same checks as the console's Remove + data. Without download roots it fails and is retried with backoff.

The event log gets one entry per torrent, which also reaches notifications, naming the limit and where it came from, e.g. "Share limit reached: ratio 2.00 ≥ 2.00 (label "tv"); stopped." The audit log records the action as user `automation`.

An action is keyed by the torrent, the limit, its value and the torrent's finish time, and runs at most once (the runner remembers keys for 30 days, across restarts). So a torrent started again after its limit stopped it keeps seeding; raising the limit, or the torrent finishing again, arms it again. Taking over a torrent is keyed the same way.

The dry run (`GET /api/v1/automation/preview`) lists what limits would do now.

## API

- `GET /api/v1/share-limits` returns `ShareLimitSettings`: `global` (limits, where `ratio` mirrors rtorrent's group and is read-only), `labels` (label → limits) and `minimumSeedingMinutes`.
- `PUT /api/v1/share-limits` replaces them; `global.ratio` must be left out (set it in Settings › Queue).
- `POST /api/v1/torrents/actions` with `action: "set_limits"` and `limits` (an object, or null to clear) writes the torrent level.
- `GET /api/v1/torrents/{hash}/share-limits` returns the torrent's own limits and the limits in force, each with its level (`torrent`, `label`, `global`, or `rtorrent` for the ratio group); the General tab carries the same.
- `GET /api/v1/share-limits/torrents` lists the torrents with limits of their own.
- `POST /api/v1/share-limits/preview` takes unsaved settings and returns what the limits would do now (the dry run), without saving or running anything.

## Console (E31.2)

Settings › Seeding edits the global level and the minimum seeding time, and shows the preview as you type. Settings › Labels edits each label's limits. "Share limits…" in the row menu edits the selected torrents' own limits, showing what empty fields inherit and, for one torrent, the limits in force. The General tab lists the limits in force. Two optional columns show seeding time and progress toward the nearest ratio or seeding-time limit; inactivity is known only to the server, so the column leaves it out. Times are typed as `90m`, `36h`, `3d` or `none`.
