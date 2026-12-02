# qBittorrent-compatible API

Blackbird's web server can answer qBittorrent's Web API v2, so tools built for qBittorrent (Sonarr, Radarr, Lidarr, Readarr, Prowlarr) can use Blackbird as their download client (plan E32.2, backlog B7.1). It is a translation layer over the native API: every call goes through the same command path, audit log and guards, as the signed-in Blackbird user.

## Turning it on

Off by default. In `config.toml`:

```toml
[qbittorrent]
enabled = true
```

It is served under `/api/v2` (below `base_path`, if set). In Sonarr or Radarr, add a **qBittorrent** download client with Blackbird's host and port, a Blackbird user name and password, and the category you want (`tv-sonarr`, `radarr`). Leave "Use SSL" to match how Blackbird is served.

## Signing in

`POST /api/v2/auth/login` takes `username` and `password` (form fields), checks them against Blackbird's users with the console's rate limits, and answers `Ok.` with a `SID` cookie, or `Fails.`. After too many failures it answers 403, as qBittorrent does when it bans an address. The `SID` is a Blackbird session: it shows in the console's list of signed-in devices and can be revoked there. Requests without a session get 403 `Forbidden`. A request that carries an `Origin` from another site is refused on endpoints that change something, as qBittorrent's CSRF check does. The console's own session cookie, a trusted proxy header and `--no-auth` work too.

## Versions

`app/webapiVersion` answers `2.11.2` and `app/version` `v5.0.0`: tools choose their code path from these, and 2.11 (qBittorrent 5.0) is the one with `start`/`stop` and the `stoppedDL`/`stoppedUP` states. They are compatibility claims, not Blackbird's own version, which `app/buildInfo` includes as `blackbird`.

## Concepts

| qBittorrent | Blackbird |
|---|---|
| category | label (`d.custom1`); categories created through this API are remembered with their save path even before a torrent uses them |
| tags | tags (docs/spec/tags.md), shown joined with `", "` |
| save_path | the folder holding the torrent's data |
| content_path | the file of a single-file torrent, or a multi-file torrent's folder |
| share limits (ratio, seeding time, inactive seeding time) | share limits (docs/spec/share-limits.md); `-2` means inherit (use global), `-1` no limit |
| queue priority (top, bottom, up, down) | the download queue |
| force start | force start (`force_start`) and return to queue |
| delete with files | remove with data, inside the download roots |

## States

| qBittorrent state | Blackbird status |
|---|---|
| `downloading` / `forcedDL` | Downloading (forced) |
| `stalledDL` | Stalled |
| `metaDL` | Fetching metadata |
| `uploading` / `stalledUP` / `forcedUP` | Seeding, uploading now or not (forced) |
| `queuedDL` / `queuedUP` | Queued, incomplete or complete |
| `stoppedDL` / `stoppedUP` | Paused or Completed (stopped), incomplete or complete |
| `checkingDL` / `checkingUP` | Checking |
| `missingFiles` | Errored with rtorrent's missing-files messages (W-S6) |
| `error` | any other error |

`torrents/info`'s filters: `all`, `downloading`, `seeding`, `completed`, `stopped` and `paused`, `running` and `resumed`, `active`, `inactive`, `stalled`, `stalled_uploading`, `stalled_downloading`, `checking`, `moving` (always empty) and `errored`.

## Endpoints

| Endpoint | Notes |
|---|---|
| `auth/login`, `auth/logout` | above |
| `app/version`, `app/webapiVersion`, `app/buildInfo` | above |
| `app/preferences` | `save_path` (rtorrent's default directory), `temp_path` (the incomplete folder), share limits (`max_ratio` is rtorrent's ratio group), `max_ratio_act`, the queue, the listening port and limits |
| `app/setPreferences` | accepted and **ignored** (logged): settings are changed in Blackbird's console |
| `app/defaultSavePath`, `transfer/info` | |
| `torrents/info` | `filter`, `category` (empty means none), `tag` (empty means untagged), `hashes` (`a|b`), `sort`, `reverse`, `limit`, `offset` |
| `torrents/properties`, `torrents/files`, `torrents/trackers` | `hash`; 404 `Torrent hash was not found` |
| `torrents/add` | `urls` (magnet links, http(s) .torrent links, bare hashes; one per line) and `torrents` files; `savepath`, `category` (its remembered save path applies when there is no `savepath`), `tags`, `stopped`/`paused`, `skip_checking`. Answers once the engine lists the new torrents (up to 3 s), as qBittorrent lists a torrent as soon as the call returns. `Fails.` when nothing was added; 415 for an invalid .torrent |
| `torrents/delete` | `hashes` (`all` too), `deleteFiles` (see differences) |
| `torrents/stop`/`pause`, `start`/`resume`, `recheck`, `reannounce` | |
| `torrents/setForceStart` | `value` true or false |
| `torrents/topPrio`, `bottomPrio`, `increasePrio`, `decreasePrio` | the queue |
| `torrents/categories`, `createCategory`, `editCategory`, `removeCategories`, `setCategory` | categories are labels |
| `torrents/tags`, `addTags`, `removeTags`, `createTags` (no-op), `deleteTags` | |
| `torrents/setLocation` | moves the data like the console's Move data (inside the download roots) |
| `torrents/setShareLimits` | `ratioLimit`, `seedingTimeLimit`, `inactiveSeedingTimeLimit` |
| `torrents/filePrio` | `hash`, `id` (`0|1`), `priority` 0 (skip), 1 (normal), 6 and 7 (high) |

Values are booleans `true`/`false` in any case (Radarr sends `False`). Unknown hashes are ignored by commands, as in qBittorrent.

## Not supported

`sync/maindata` and `sync/torrentPeers` (used by qBittorrent's own web UI and some mobile apps), RSS, search, `log/*`, per-torrent speed limits (`setDownloadLimit`, `setUploadLimit`), `toggleSequentialDownload`, `toggleFirstLastPiecePrio`, `setSuperSeeding`, `setAutoManagement`, `rename`, `renameFile`, `renameFolder`, `addPeers`, `addTrackers`, `editTracker`, `removeTrackers`, `torrents/export` and `app/shutdown`. They answer 404, as an unknown endpoint does in qBittorrent.

## Differences from qBittorrent

- **Names before metadata.** A magnet link without metadata yet is named by rtorrent `<HASH>.meta`; qBittorrent shows the link's `dn`. Tools match downloads by hash, so this is cosmetic.
- **Delete with files.** When a torrent's data can't be deleted (nothing on disk yet, or outside the download roots), the torrent is still removed, and its event log says why the data stayed. Sonarr and Radarr send `deleteFiles=true` when they remove a download from the client.
- **Magnets with DHT off.** rtorrent refuses a magnet link without a tracker when DHT is disabled, while answering the load as if it worked. Blackbird checks that each added torrent exists and reports "a magnet link needs DHT, or a tracker in the link" instead of `Ok.` (this applies to the native API too).
- **Activity.** `last_activity` is the last time the share-limits rule saw the torrent move data since the server started, else its completion or addition time.

## Verification

Requests from Sonarr 4.0.20 and Radarr 7.0.3 (LinuxServer.io images) were recorded against Blackbird and rtorrent 0.15.7 with `BLACKBIRD_QBT_RECORD`. Each app's recording covers:
- saving the download client and its connection test (sign-in, versions, preferences, categories, creating its category, listing its torrents);
- a release pushed through `release/push` and sent to the client;
- the app polling its downloads;
- removing the download from the queue with "remove from client".

`internal/api/testdata/qbt-sonarr.jsonl` and `qbt-radarr.jsonl` hold those recordings (passwords redacted), and `TestQbittorrentAPIReplaysSonarrAndRadarr` replays them against the mock daemon. It checks each status code, each text answer, and that every JSON field the apps read is still there.

### Manual check

To repeat it by hand with the Docker harness (docker/rtorrent-0.15) running:

1. Start the web server with `[qbittorrent] enabled = true`, a user for the apps, and `BLACKBIRD_QBT_RECORD=arr.jsonl` to record.
2. Start the apps on the host network:

   ```sh
   docker run -d --name sonarr --network host -e PUID=$(id -u) -e PGID=$(id -g) -v $PWD/sonarr:/config lscr.io/linuxserver/sonarr:latest
   docker run -d --name radarr --network host -e PUID=$(id -u) -e PGID=$(id -g) -v $PWD/radarr:/config lscr.io/linuxserver/radarr:latest
   ```

3. In each app (http://localhost:8989 and :7878), add a qBittorrent download client pointing at the web server; the connection test must pass.
4. Add a series or movie, then push a release with a magnet link that names a tracker (`POST /api/v3/release/push`, or use an indexer). The torrent appears in Blackbird with the app's category as its label, and in the app's queue.
5. Remove it from the app's queue with "Remove from download client": it disappears from Blackbird, with an audit line and, when its data couldn't be deleted, a warning in its event log.
