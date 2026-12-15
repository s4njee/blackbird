# Blackbird live protocol v0

[schema.json](schema.json) defines the WebSocket frames and REST DTOs. The table column names and order are in [dto.go](dto.go). JSON names are camel case. Timestamps are Unix seconds, sizes are bytes, rates are bytes per second, and ratios are numbers such as `2.41`. Counts, bytes, sequences, and timestamps sent as numbers must be safe JS integers. An unavailable numeric value is `null`.

## WebSocket `/api/live`

Send one UTF-8 JSON object per text message. Negotiate permessage-deflate. The production endpoint requires the session cookie (or proxy header) and an Origin matching the server's own address. An invalid client frame closes the connection with status 1008. The development fake is loopback-only and checks the request origin.

| Direction | Frame | Example or shape |
|---|---|---|
| S → C | `hello` | `{"t":"hello","version":0,"serverVersion":"dev","epoch":"e1","daemon":{"version":"0.15.7","libtorrent":"0.15.7","rpc":"json"},"columns":["hash","name","down"],"user":{"name":"demo","role":"admin"},"roots":["/srv/downloads"]}` |
| S → C | `snapshot` | `{"t":"snapshot","epoch":"e1","seq":10,"ids":[7],"cols":[["0000000000000000000000000000000000000007"],["debian.iso"],[10000]],"dict":{"labels":["","iso"],"trackers":[""],"directories":["/mnt/data"],"messages":[""]}}` |
| S → C | `delta` | `{"t":"delta","seq":11,"added":{"ids":[],"cols":[[],[],[]]},"removed":[],"changed":[[7,2,12000]],"dict":{"labels":["kernel"],"trackers":[],"directories":[],"messages":[]},"dictBase":{"labels":2,"trackers":1,"directories":1,"messages":1}}` |
| S → C | `global` | `{"t":"global","point":{"ts":1795500000,"down":12000,"up":9000},"data":{"down":12000,"up":9000,"downLimit":0,"upLimit":0,"altLimits":false,"downloaded":123456,"uploaded":456789,"dhtNodes":1204,"port":51413,"uptime":null,"connected":true,"queueLease":null,"portStatus":{"status":"open","how":"A peer connected to rtorrent in the last hour, so the port is reachable."}}}` (`portStatus`, E32.3, is open, closed, probably-closed or unknown with the sentence the status bar shows; absent before the first check) |
| S → C | `history` | `{"t":"history","points":[{"ts":1795500000,"down":12000,"up":9000}]}` |
| S → C | `detail` | `{"t":"detail","hash":"0000000000000000000000000000000000000007","tab":"files","data":[{"path":"debian.iso","size":100000,"done":50000,"priority":"normal"}]}` |
| S → C | `event` | `{"t":"event","ts":1795500000,"level":"warn","message":"Tracker timed out"}` |
| S → C | `resync` | `{"t":"resync","epoch":"e1"}` |
| C → S | `sub` | `{"t":"sub","torrents":true,"global":true,"history":true}` |
| C → S | `focus` | `{"t":"focus","hash":null,"tab":"peers"}` |
| C → S | `visible` | `{"t":"visible","ids":[7,9]}` |
| C → S | `visibility` | `{"t":"visibility","hidden":false}` |

The abbreviated column list in the examples shows the encoding. A real `hello` sends the full ordered list. It is followed by an initial snapshot under the same epoch. By default the client receives torrent updates and global points. A `sub` replaces these subscriptions. History is a one-time snapshot of up to 3,600 ascending points; subsequent points arrive in `global`.

Rows use parallel columns in `hello` order, each with exactly one entry per id. IDs are u32s stable for a row's life in an epoch and can be reused after removal. Hashes and names are strings. Size, completed bytes, rates and added time are nonnegative numbers. Status is a canonical status string from the schema. Seeds and peers are connected counts. ETA is nullable. Ratio is uploaded over completed bytes. Labels, trackers, directories, messages and tags are zero-based indices into their corresponding string dictionaries. A tags dictionary entry is a whole tag list in canonical form (`iso,linux`, see [`docs/spec/tags.md`](../../docs/spec/tags.md)); split it on commas. Index and sequence constraints span fields and are verified by the client.

`dict` on a snapshot replaces all dictionaries. On a delta, `dict` holds additions and `dictBase` gives the index of the first addition in each list. Entries below the client's current length are ones it already has, from a snapshot taken between deltas; skip them and append the rest. A base above the client's length is a gap and needs a new snapshot. Dictionaries only grow within an epoch.

Each `changed` run is `[id, columnIndex, value, ...]` with one or more column/value pairs. Within a delta, process dictionary additions, removals, new rows, then change runs. An added id that already exists replaces the row, and removing an unknown id does nothing: a snapshot can already include changes that the next delta repeats. There is at most one delta per second per client. Deltas advance the sequence by one. A detected gap requires a new snapshot; the client can reconnect if a fresh snapshot has not arrived. `resync` announces an imminent replacement snapshot. Clear decoded rows on resync or epoch change and restore selection by hash.

`hello.daemon` is null until the server has talked to rtorrent. `hello.roots` lists the configured download roots; when it is empty the server can't see torrent data, so the console turns off moving data and removing it. A browser that falls behind by more than 8 MiB of queued frames has its pending deltas dropped and gets `resync` and a fresh snapshot once it catches up. The server pings every 30 seconds. It allows 100 connections, 20 per user, by default (`[live]` in the config); more get HTTP 429. Engine events become `event` frames; audit records of commands stay in the server log.

A hidden connection receives nothing. On return the server sends `resync` and a replacement snapshot. The server treats `visible` ids as polling hints and caps their number at 200. `focus` with a null hash clears detail delivery. The `detail` payload maps `general`, `files`, `peers`, `trackers`, `transfer`, and `pieces` to the same DTO as the corresponding HTTP GET. Pieces use an MSB-first bitfield and one hex byte per availability entry.

## REST `/api/v1`

Use JSON unless otherwise specified. In production the session cookie identifies the user and authenticated mutations check Origin and `X-CSRF-Token`. Login checks Origin. Session logout clears the cookie. Errors use `ErrorResponse`, for example `{"error":"invalid request"}`. The aggregate result of a valid batch uses HTTP 200 and includes successful and failed hashes separately.

| Method and path | Request | Response |
|---|---|---|
| POST `/session` | `Login`, e.g. `{"username":"demo","password":"example"}` | `Session`, e.g. `{"user":{"name":"demo","role":"admin"},"csrfToken":"token"}` |
| GET `/session` | — | `Session` |
| DELETE `/session` | — | `OK`, e.g. `{"ok":true}` |
| GET `/sessions` | — | `SessionList` for the signed-in user |
| DELETE `/sessions/{key}` | — | `OK` |
| POST `/password` | `PasswordChange` with current and new passwords | Fresh `Session` for this browser |
| POST `/torrents` | `AddLinks`, e.g. `{"uris":["https://example.invalid/a.torrent"],"options":{"start":true}}`, or multipart with repeated `files` and JSON `options` | `AddResult`, e.g. `{"accepted":["https://example.invalid/a.torrent"],"failed":[]}` |
| POST `/torrents/actions` | `ActionRequest`, e.g. `{"action":"start","selector":{"filter":{"status":"stopped"},"except":[]}}` | `BatchResult` |
| POST `/torrents/remove` | `RemoveRequest`, e.g. `{"hashes":["0000000000000000000000000000000000000007"],"withData":false}` | `BatchResult` |
| POST `/torrents/move` | `MoveRequest`, e.g. `{"selector":{"filter":{"label":"iso"},"except":[]},"directory":"/mnt/data/iso"}` | `BatchResult` |
| GET `/torrents/{hash}/general` | — | `General`: the General tab, e.g. `{"hash":"…","name":"debian.iso","size":100000,"completed":50000,"downloadedSession":50000,"uploaded":25000,"ratio":0.5,"pieceSize":16384,"pieces":7,"swarmSeeds":40,"nextAnnounce":1795000600,"added":1795000000,"metadata":true,"createdBy":"mktorrent 1.1","comment":"Official image",…}`. Times are Unix seconds, 0 when unknown. `metadata` is false when the server couldn't read rtorrent's session copy of the .torrent (`session_dir`), in which case `createdBy` and `comment` are unknown. |
| GET `/traffic` | Optional `period=day\|month\|year`, `group=total\|label\|tracker`, `from`, `to`, `key`, `export=csv` | `TrafficReport`: UTC period totals or estimated label/tracker totals. A group filter uses the opaque `key` returned by the report. Export returns exact byte counts as CSV. |
| GET `/torrent-history` | Optional `kind`, `label`, `tracker`, `q`, `offset`, `limit`, `export=csv` | `TorrentHistory`: observed adds, completions and removals, newest first. An empty label selects unlabeled torrents. CSV exports all matching retained records. |
| GET `/rss` | — | Administrator-only `RSSView` with subscriptions, status and recent outcomes. |
| PUT `/rss` | `RSSSettings` | Replaces administrator-managed subscriptions and ordered rules. Empty feed IDs are assigned by the server. |
| POST `/rss/preview` | `RSSFeed` | `RSSPreview`: recent titles and the first matching rule, without saving, opening attachments, or adding torrents. |
| POST `/rss/{id}/check` | — | Schedules an enabled subscription for a check using its saved settings. |
| GET `/system-log` | Optional `source`, `level`, `q`, `hours`, `limit`, `export=1` | Administrator-only `SystemLog`. Export returns a redacted text attachment with timestamps, levels, sources and safe summaries. |
| GET `/diagnostics` | — | Administrator-only `DiagnosticReport` with read-only checks and a redacted preview. |
| POST `/diagnostics/port` | — | Administrator-only `PortStatus` from the configured external checker. No checker URL can be supplied by the browser. |
| GET `/transfer-schedule` | — | `TransferScheduleStatus`: saved Monday-first schedule, current mode and next transition. |
| PUT `/transfer-schedule` | `TransferSchedule` | The same status after saving the weekly schedule. |
| GET `/watch-folders` | — | `WatchFolders`: the watched folders (E31.4). |
| PUT `/watch-folders` | `WatchFolders` | The same, as saved. Watched paths must be absolute, inside a download root and outside `.added`. Optional recursive routing mirrors subfolders and applies an inferred label only if no explicit label is set. |
| POST `/watch-folders/preview` | `WatchPreview` | `WatchRoute`: resolved placement and label for a relative .torrent or .magnet path, without saving or importing. |
| GET `/watch-folders/history` | — | `WatchHistory`: the most recent 200 import results and skips, newest first. |
| GET `/share-limits` | — | `ShareLimitSettings`: the label and global share limits and the minimum seeding time (docs/spec/share-limits.md). `global.ratio` mirrors rtorrent's seeding ratio group: its minimum ratio when the group is on, -1 when it's off. |
| PUT `/share-limits` | `ShareLimitSettings` without `global.ratio` | The same, as saved. Limits are checked as in the spec; a label with an empty object is dropped. |
| GET `/torrents/{hash}/share-limits` | — | `TorrentShareLimits`: the torrent's own limits and the limits in force, each with its level (`torrent`, `label`, `global`, or `rtorrent` for the ratio group). The General payload carries the same `shareLimits`. |
| GET `/share-limits/torrents` | — | `TorrentLimitList`: every torrent with limits of its own, by hash. |
| POST `/share-limits/preview` | `ShareLimitSettings` | `AutomationPreview`: what the share limits would do now with these settings, without saving or running anything. `global.ratio` is ignored. |
| GET `/torrents/{hash}/files/{index}/data` | — | The file's bytes (E32.1), as an attachment with its type from the extension, `Accept-Ranges: bytes` and range requests (206, 416), `Cache-Control: no-store, private`. The path comes from rtorrent's file list and the torrent's folder, never the request; a multi-file torrent's file must stay inside its folder, and the resolved path (symlinks followed) must be inside `download_roots` (403 otherwise). 409 without roots or when the file isn't fully downloaded. `?check=1` runs every check and answers 204 without sending data. |
| GET `/torrents/{hash}/files/{index}/media-info` | — | `MediaInfo`: container and stream metadata for one completed file inside `download_roots`. Returns 409 for an incomplete file, 422 for unsupported media and 503 when the server has no suitable `ffprobe`. The client supplies an index, never a path. |
| GET `/torrents/{hash}/data.zip?folder=` | — | A folder of the torrent (a path inside it; empty for all of it) as an uncompressed zip, streamed file by file without buffering; entries are named from the folder (`Name/…`). Files set to Skip are left out; 409 while any other file there isn't complete; 404 when nothing matches. A failure halfway aborts the connection rather than sending a broken zip. `?check=1` as above. Downloads are audited and limited per user to 4 at once and 60 a minute (429 with `Retry-After`). |
| GET `/torrents/{hash}/why` | — | `Why`: why the torrent isn't downloading, e.g. `{"hash":"…","answers":[{"code":"stopped","severity":"blocking","message":"Stopped. Start it to download.","action":"start"}]}`. Answers come most important first and there is always at least one; codes, severities, actions and wording are in [docs/spec/why.md](../../docs/spec/why.md). The server reads free space and file priorities from rtorrent only when a rule needs them. Focusing the `why` tab over the live connection polls nothing; the console fetches this endpoint instead. |
| GET `/torrents/{hash}/files` | — | `Files`, e.g. `[{"path":"debian.iso","size":100000,"done":50000,"priority":"normal"}]` |
| GET `/torrents/{hash}/peers` | — | `Peers`, e.g. `[{"id":"a1b2","address":"192.0.2.1","port":51413,"client":"rTorrent","have":0.5,"down":12000,"up":9000,"flags":"E"}]` |
| GET `/torrents/{hash}/trackers` | — | `Trackers`, e.g. `[{"url":"https://tracker.invalid/announce","enabled":true,"seeds":40,"peers":12,"nextAnnounce":null,"failures":0}]` |
| GET `/torrents/{hash}/transfer` | — | `Transfer`, e.g. `{"size":100000,"done":50000,"downloaded":50000,"uploaded":25000,"down":12000,"up":9000,"ratio":0.5,"eta":4,"directory":"/mnt/data","private":false,"pieceSize":16384,"pieces":7,"wasted":0,"peersConnected":3,"peersMax":50,"seeds":1,"peers":2,"added":1795000000,"started":1795000100,"history":[{"ts":1795000200,"down":12000,"up":9000}]}`. `wasted` is `d.skip.total`; `history` is the last 5 minutes, one point per second with activity |
| GET `/torrents/{hash}/pieces` | — | `Pieces`, e.g. `{"count":4,"size":16384,"have":"c0","availability":"01020200"}` |
| GET `/torrents/{hash}/magnet` | — | `Magnet`, e.g. `{"uri":"magnet:?xt=urn:btih:0000000000000000000000000000000000000007"}` |
| POST `/torrents/{hash}/files/priority` | `FilePriority`, e.g. `{"indexes":[0],"priority":"high"}` | `OK` |
| POST `/torrents/{hash}/peers` | `PeerAction`, e.g. `{"action":"ban","ids":["a1b2"]}` (ids from `Peer.id`; a ban also disconnects) | `OK` |
| POST `/torrents/{hash}/trackers` | `TrackerMutation`, e.g. `{"action":"enable","index":0}` or `{"action":"add","url":"https://tracker.invalid/announce","group":0}` | `OK` |
| GET, PATCH `/settings` | For PATCH, `Settings` with only changed keys, e.g. `{"values":{"protocol.pex":true}}` | GET: `Settings`; PATCH: `SettingsResult` with every value and the keys that failed |
| GET `/settings/rc-snippet` | — | `RCSnippet`, e.g. `{"text":"protocol.pex.set = yes\n"}` |
| GET `/stats` | — | `Stats`, e.g. `{"volumes":[{"path":"/mnt/data","total":8000000,"free":4900000}],"labels":[{"label":"iso","bytes":100000}]}` |
| GET `/disk-space` | — | `DiskSpaceView`: saved thresholds, latest check, and per-filesystem status for monitored download folders. Unavailable folders have null capacity and free space. |
| PUT `/disk-space` | `DiskSpaceSettings` | Administrator-only. Saves percentage and GiB thresholds and requests a check. Zero disables that threshold. Custom paths must be inside download roots. Returns `DiskSpaceView`. |
| GET `/automation/preview` | — | `AutomationPreview`, e.g. `{"actions":[{"rule":"share-limits","reason":"Ratio 2.00 reached the label's limit of 2.00","hashes":["0000000000000000000000000000000000000007"]}]}`: what the server's automation rules would do now, without doing it. `blocked` says why an action is waiting (for example, another client owns the queue). |
| GET `/fs/complete?path=` | URL-encoded path prefix | `CompletePath`, e.g. `{"paths":["/mnt/data/iso"]}` |
| GET, PATCH, PUT `/prefs` | For PATCH, changed `Preferences` fields, e.g. `{"sort":"down","descending":true}`; PUT replaces them all | `Preferences` |

`Targets` is exactly one nonempty `hashes` array or a `selector`, with duplicates disallowed. Empty filters select all locally visible records and `except` subtracts hashes. `set_label` requires `label`, `set_priority` requires `priority` in 0–3, and `queue_move` requires `queuePosition`. A partial result looks like `{"ok":[],"failed":[{"hash":"0000000000000000000000000000000000000007","fault":"torrent disappeared"}]}`. The production server treats unsupported add options as input errors.

`/healthz` returns `ok` and `/metrics` uses the Prometheus text format. These routes sit outside `/api/v1`.

## Scripting with curl

Sign in once, keep the cookie, and send the returned CSRF token with every change:

```sh
base=http://127.0.0.1:8080
token=$(curl -s -c jar -H 'Content-Type: application/json' \
  -d '{"username":"admin","password":"…"}' "$base/api/v1/session" | jq -r .csrfToken)

# Pause two torrents
curl -s -b jar -H "X-CSRF-Token: $token" -H 'Content-Type: application/json' \
  -d '{"action":"pause","hashes":["0000000000000000000000000000000000000007","0000000000000000000000000000000000000009"]}' \
  "$base/api/v1/torrents/actions"

# Label every downloading torrent except one; retry safely with the same key
curl -s -b jar -H "X-CSRF-Token: $token" -H 'Content-Type: application/json' -H 'Idempotency-Key: relabel-1' \
  -d '{"action":"set_label","label":"iso","selector":{"filter":{"status":"downloading"},"except":["0000000000000000000000000000000000000007"]}}' \
  "$base/api/v1/torrents/actions"

# Move a torrent to the top of the queue
curl -s -b jar -H "X-CSRF-Token: $token" -H 'Content-Type: application/json' \
  -d '{"action":"queue_move","queueMove":"top","hashes":["0000000000000000000000000000000000000009"]}' \
  "$base/api/v1/torrents/actions"
```

Actions are `start`, `pause`, `stop` (`d.stop` and `d.close`), `recheck`, `reannounce`, `force_start`, `set_label` (with `label`), `set_priority` (with `priority` 0–3: off, low, normal, high), `add_tags`, `remove_tags` and `set_tags` (with `tags`; an empty list clears them with `set_tags`), `set_limits` (with `limits`, a `ShareLimits` object; null or `{}` clears the torrent's own limits), and `queue_move` (with `queueMove` top/up/down/bottom, or a 1-based `queuePosition`). A selector's filter has the browser's meaning: `status` is a sidebar group, `label` and `tracker` match exactly (an empty label means unlabeled), `failing: true` keeps torrents whose every tracker is failing (the `failing` live column), `tag` keeps torrents with that exact tag, and `search` terms must all match the name, or `label:`, `tag:`, `tracker:`, `path:`, `hash:` or `status:` with a value. Status groups beyond the five base ones overlap: `completed`, `active`, `inactive`, `queued` and `stalled` (see `docs/spec/status.md`). A request with an `Idempotency-Key` that is retried within 60 seconds gets the first response again (with `Idempotent-Replayed: true`); the same key with a different body is refused with 422. Every change is written to the server log as an `audit` line with the user, address, action, count and first five hashes.

## Adding torrents

`POST /api/v1/torrents` takes either JSON `AddLinks` (one magnet link or http(s) URL per entry, as typed one per line) or `multipart/form-data` with repeated `files` parts (.torrent files) and an optional JSON `options` part. Up to 100 items, each .torrent up to 10 MiB.

```sh
curl -s -b jar -H "X-CSRF-Token: $token" -F 'files=@debian.torrent' \
  -F 'options={"label":"iso","directory":"/mnt/data/iso","topOfQueue":true}' "$base/api/v1/torrents"
```

Every item gets a result; one bad item doesn't stop the rest. Bad links are reported by line (`line 2: not a magnet link or http(s) URL`). Magnets need `urn:btih:` with 40 hex or 32 base32 characters, or a `urn:btmh:` SHA-256 multihash. The server downloads http(s) URLs itself (10 s, 10 MiB) and refuses addresses on private, loopback or link-local networks unless `fetch.allow_private` is set; the check applies to the address actually dialed, after redirects. A torrent already in rtorrent fails with `already added as <name>`; with `mergeTrackers` its new trackers are added to the existing one.

Options: `directory` (absolute; omitted, the server uses the adding user's folder for the label (`labelPaths`) or rtorrent's default, through the incomplete folder when one is set, see below), `label`, `start` (default true), `topOfQueue` (sets `rstorrent.qpos` to 0, like the desktop), and `skipHashCheck`, which needs a .torrent file and a directory inside `download_roots` where every file already exists with the right size; the server then adds libtorrent resume data. `sequential` is refused because rtorrent has no such mode. Torrents are sent with `load.raw*` or `load.start`/`load.normal` and the same load commands as the desktop (`d.directory.set`, `d.custom1.set`, `d.custom.set=addtime`).

## Removing and moving data

`POST /torrents/remove` with `"withData":false` calls `d.erase` and leaves the files. With `"withData":true` the server deletes the data itself, never through rtorrent's `execute`, and only when `download_roots` is configured and the server sees the same files as rtorrent (otherwise 409). Each torrent's data (its folder, or its single file) must be inside a root, must not be a root, the filesystem root or a home directory, and must not overlap the data of any torrent that stays. A refused torrent stays in rtorrent and is listed in `failed`. The torrent is erased first so rtorrent closes its files; with `trash_dir` set the data is moved there instead of deleted.

**Incomplete folder (E31.3).** With `rstorrent.incomplete_dir` set (Settings › Directories), or a label's own folder in the user's `labelIncomplete` preference, a torrent added without a `directory` loads into that folder with `d.custom.set=rstorrent.move_to,<final folder>`. The final folder is the label's folder, else rtorrent's default directory. rtorrent's move rule (docs/spec/automation.md) moves it there when it finishes. A `.torrent` whose data the server can already see in the final folder, or one added with `skipHashCheck`, loads straight into the final folder. The torrent's log reports the move, or, five minutes after finishing, that it didn't happen.

`POST /torrents/move` takes `directory`, `moveData` (default true) and `recheck`. Validation failures come back at once in `failed`; accepted torrents are listed in `ok` and moved in the background, one at a time across the server. Each is stopped, its data moved (renamed, or copied, size-checked and the source deleted across filesystems), rtorrent pointed at the new place, optionally rechecked, and restarted if it was running. Progress and the outcome arrive as `event` frames and in the torrent's log (`Moving to …`, `Copying data: 40%`, `Moved to …`, or `Move failed, nothing changed: …`). If rtorrent refuses the new directory the data is moved back. Moving data needs the source and destination inside the roots; with `moveData:false` only rtorrent's directory changes.

`GET /fs/complete?path=` lists up to 50 subdirectories for autocompletion, only inside the roots and never through a symlink that leads out of them. An empty path lists the roots.

## Settings, stats and preferences

`/settings` values are keyed by rtorrent's own key names (`network.port_range`, `throttle.global_down.max_rate`, `protocol.encryption`, …) or `rstorrent.*` for settings the server keeps: alternative limits (`rstorrent.alt.enabled`, `.down`, `.up`, `.schedule`) and the queue (`rstorrent.queue.enabled`, `.max_downloads`, `.max_seeds`, `.slow_kib`, `.slow_minutes`). The catalogue in `internal/settings` lists every key with its section, unit, range and hint. GET includes the ordered catalogue with labels and choice options, plus the configured polling overrides and current T1, T2 and backoff values. Rates are KiB/s. PATCH validates every key, applies the valid ones in catalogue order one at a time, and reports the others in `failed`, so a partial failure is a normal 200. `protocol.encryption` and `dht.mode` can't be read back from rtorrent 0.15, so GET shows the last value the console set, or null.

Alternative limits are enforced by the server. Turning them on remembers the normal limits and applies the alternative ones; turning them off restores the normal limits exactly. While they are on, the two limit keys show and edit the normal limits. A schedule such as `mon-fri 09:00-18:00` (or `daily`, or a range across midnight) switches them at the start and end of the window; a manual change holds until the next edge. If rtorrent restarts while they are on, the server applies them again. The `global` frame's `altLimits` follows them. The queue settings reach the engine, which enforces them only while it holds the queue lease (E26.3). The `rstorrent.move_completed` setting stores a destination draft. E26.1 defines installing the shared daemon rule.

`/settings/rc-snippet` renders rtorrent's values as `.rtorrent.rc` lines. `/stats` reports each configured volume (`total` and `free` are null when the server can't see it), bytes per label, and this rtorrent session's totals; `uptime` is null because rtorrent can't report its start time. `/prefs` holds per-user console preferences, including label colours and paths, accent, table layout and browser notification choices.

## Working with the contract

Run `pnpm -C web/ui gen:protocol` after changing the schema and `go test ./protocol` from `web` to validate the Go wire shapes. The fake server returns canned responses. Run `go run ./cmd/fakelive --torrents 10000 --churn 2500` from `web`. To inspect a full snapshot with the CLI, use `websocat -B 16777216 ws://127.0.0.1:8090/api/live`. To use it from Vite, set `BLACKBIRD_DEV_BACKEND=http://127.0.0.1:8090`.
