# Blackbird backlog: a full-featured client

`plan.md` takes Blackbird to 2.0: a fast web console and desktop client for rtorrent, with the core torrent workflow. This backlog lists what comes after, so that Blackbird can replace ruTorrent or qBittorrent for someone who relies on them every day.

It is a backlog, not a plan. Items aren't scheduled and don't have stories yet. When one is picked up, it graduates into `plan.md` as an epic (see [Graduating an item](#graduating-an-item)).

**Contents**
1. [How to read this](#how-to-read-this)
2. [Where we start from](#where-we-start-from)
3. [Suggested order](#suggested-order)
4. [B1 Torrent management](#b1-torrent-management)
5. [B2 Detail panel](#b2-detail-panel)
6. [B3 Automation](#b3-automation)
7. [B4 Creating and finding torrents](#b4-creating-and-finding-torrents)
8. [B5 Files and data](#b5-files-and-data)
9. [B6 Network and connection](#b6-network-and-connection)
10. [B7 Integrations, users and access](#b7-integrations-users-and-access)
11. [B8 Interface](#b8-interface)
12. [B9 Statistics and monitoring](#b9-statistics-and-monitoring)
13. [What rtorrent can't do](#what-rtorrent-cant-do)
14. [Graduating an item](#graduating-an-item)

---

## How to read this

Each item has an ID, a priority and a size.

| Priority | Meaning |
|---|---|
| **P1** | People switching from ruTorrent or qBittorrent notice it missing in the first week. |
| **P2** | Used regularly by a good share of users; expected in a full client. |
| **P3** | Niche, heavy to build, or nice to have. |

| Size | Rough effort |
|---|---|
| **S** | A day or two |
| **M** | Up to a week |
| **L** | One to three weeks |
| **XL** | More; needs a design pass and probably a spike first |

Each item also says:
- **Parity:** the qBittorrent feature or ruTorrent plugin it matches, so behaviour can be compared.
- **rtorrent:** how it's done. *Native* means an rtorrent RPC method exists. *Server* means the Go server (`rstorrent-web`) does the work itself. *Verify* means we think rtorrent supports it, but it must be confirmed against rtorrent 0.15 in a spike before building on it.

Status markers, as in `plan.md`: `[ ]` open · `[~]` partly there today · `[→ E28]` graduated into the plan · `[-]` dropped (with a reason).

**The desktop app.** Items are written for the web console, which most ruTorrent and qBittorrent users will compare it with. Anything implemented by the Go server is shared by every web user automatically. When the desktop should get an item too, the item says so; otherwise it's web-only until a later plan milestone brings it to the desktop.

---

## Where we start from

What Blackbird already does or has planned, so items here don't repeat it:

- **Done (M13–M17):** live table for 50k torrents; status, label and tracker filters with faceted counts; search with `label:` `tracker:` `path:` `hash:` `status:`; start, pause, stop, recheck, reannounce, priority, queue moves; labels with colours and a default folder; Add torrent (magnets, URLs, files, drop, paste, magnet handler); move data; remove with or without data (with an optional trash folder); detail panel (Files with priorities, Peers with disconnect and ban, Trackers with add and enable/disable, Transfer, Pieces); settings mapped to rtorrent keys; alt speed limits with a weekly schedule; statistics; browser notifications; sessions and password change.
- **Planned in `plan.md`:** move on complete (E26.1), a global stop-seeding ratio (E26.2), queue ownership between clients (E26.3), hardening, accessibility, packaging (M18), desktop restyle and multi-server (M19–M20).
- **Out of scope for 2.0** (`plan.md` §1), and therefore the core of this backlog: torrent creation, RSS, search, plugins, several daemons per server, a mobile layout.

---

## Suggested order

The first wave closes the gaps that most often send people back to their old client. Within each wave, items are roughly in the order to build them.

**Wave 1: daily-driver parity** — planned as **M22** in `plan.md` (epics E28–E32, release 2.1)
1. B3.1 Share limits per torrent (ratio, seeding time, inactivity) with actions
2. B1.2 Tags, alongside labels
3. B3.3 Watched folders
4. B3.2 Incomplete folder (download elsewhere, move on finish)
5. B2.1 General tab
6. B2.4 "Why isn't this downloading?" explanations
7. B7.1 qBittorrent-compatible API, for Sonarr, Radarr, Prowlarr and other tools
8. B5.1 Download finished files from the browser
9. B1.1 More status views: Active, Inactive, Completed, Queued
10. B9.3 Port check

**Wave 2: automation and content**
B3.4 RSS feeds and download rules · B4.1 Create .torrent · B3.6 Scheduler · B6.2 IP blocklist · B6.1 Bind to a network interface (VPN) · B1.6 Speed limits per torrent · B2.2 Per-torrent log · B8.2 Notification centre · B9.1 History of finished and removed torrents

**Wave 3: breadth**
Everything else, ordered by how often it's asked for.

---

## B1 Torrent management

#### B1.1 More status views · P1 · S `[→ E29]`
- **Parity:** qBittorrent's status filters (Active, Inactive, Completed, Resumed, Stalled, Stalled uploading/downloading, Checking, Moving, Errored).
- **rtorrent:** derived from data the engine already has.
- Add Completed, Active (transferring now), Inactive, Queued and Stalled to the sidebar's status group, with faceted counts. Selectors on the server must accept them too (`Filter.status`).

#### B1.2 Tags · P1 · M `[→ E29]`
- **Parity:** qBittorrent tags (many per torrent, separate from the one category).
- **rtorrent:** stored in a custom field, for example `d.custom.set=rstorrent.tags,<comma list>`; the desktop must read the same field.
- A torrent keeps one label (qBittorrent's category) and gains any number of tags. Sidebar group, filter, `tag:` search, bulk add and remove, tag colours. Add to the Add dialog.

#### B1.3 Force start in the toolbar · P1 · S `[~]`
- **Parity:** qBittorrent "Force Resume".
- **rtorrent:** native start; the server's queue skips forced torrents.
- Today it's in the row menu only while the queue is on. Show it always, mark forced torrents in the Status column, and let Start clear the force.

#### B1.4 Saved views · P2 · M `[ ]`
- **Parity:** ruTorrent views; the Blackbird screenshot's *Views* group (Preservation, Attention…).
- **rtorrent:** none needed; saved in preferences.
- Save the current combination of filters, search, sort and columns as a named view in the sidebar. Ship two built-in views: **Attention** (errored, all trackers failing, stalled for a day, disk nearly full) and **Long-term seeding** (seeding for 30+ days or ratio over a target).

#### B1.5 Add peer · P2 · S `[ ]`
- **Parity:** qBittorrent "Add peers"; ruTorrent peer menu.
- **rtorrent:** there's no `d.add_peer`; only a global `add_peer` command exists (W-S6), so check what it does before building on it.
- From the Peers tab and the row menu: one `host:port` per line.

#### B1.6 Speed limits per torrent · P2 · M `[ ]`
- **Parity:** qBittorrent per-torrent limits; ruTorrent `throttle` plugin.
- **rtorrent:** native named throttle groups (`throttle.down`, `throttle.up`, `d.throttle_name.set`). Limits are per group, not per torrent, so a one-torrent limit gets its own group.
- Manage named groups in Settings › Bandwidth; assign from the row menu and the General tab; show the group in an optional column.

#### B1.7 First and last pieces first · P2 · S `[ ]`
- **Parity:** qBittorrent "Download first and last pieces first", so media can be previewed early.
- **rtorrent:** native `f.prioritize_first.enable` and `f.prioritize_last.enable` (they exist, W-S6; behaviour still to check).
- Toggle per torrent and per file; offer it in the Add dialog.

#### B1.8 Export .torrent · P2 · S `[ ]`
- **Parity:** qBittorrent "Export .torrent".
- **rtorrent:** rtorrent keeps a copy at `<session.path><HASH>.torrent` (W-S6); the server reads it when it can see the session folder.
- Download the .torrent for one torrent, or a zip for a selection. Magnets with no metadata yet can't be exported; say so.

#### B1.9 Edit a torrent's trackers in bulk · P2 · M `[ ]`
- **Parity:** ruTorrent `edit` plugin; qBittorrent tracker editing.
- **rtorrent:** trackers can be added and disabled but not removed or changed in place.
- For a selection: add trackers to all, disable a tracker URL everywhere, and *replace* a URL (add the new one, disable the old one). Explain plainly that disabled trackers can't be deleted.

#### B1.10 Display name · P3 · S `[ ]`
- **Parity:** qBittorrent rename torrent.
- **rtorrent:** a custom field (`rstorrent.name`); the data on disk keeps its real name.
- Show the display name in the table and search, with the real name in the General tab.

#### B1.11 Rename files and folders · P3 · L `[ ]`
- **Parity:** qBittorrent file rename.
- **rtorrent:** no native rename. The server would stop the torrent, rename on disk, and point rtorrent at the new layout. Needs a spike to see how far rtorrent tolerates it.

#### B1.12 Content layout on add · P3 · S `[ ]`
- **Parity:** qBittorrent "Content layout" (Original, Create subfolder, Don't create subfolder).
- **rtorrent:** `d.directory_base.set` versus `d.directory.set` at load time.

---

## B2 Detail panel

#### B2.1 General tab · P1 · M `[→ E30]`
- **Parity:** qBittorrent's General tab; ruTorrent's Info tab.
- **rtorrent:** mostly native fields, plus parsing the .torrent for comment, creator and creation date.
- Time active, downloaded and uploaded (this session and total), share ratio, reannounce in, connections, seeds and peers (connected and in the swarm), wasted, piece size and count, save path, created by and on, comment, added and completed dates, hash (v1), private flag, current share limits (B3.1), throttle group (B1.6).

#### B2.2 Per-torrent log · P2 · S `[~]`
- **Parity:** qBittorrent's execution log (filtered to the torrent); the screenshot's *Logger* tab.
- **rtorrent:** the engine's event log (E14.6) already records per-torrent events.
- A Log tab listing that torrent's events (added, moved, tracker errors, rechecks, actions and who took them).

#### B2.3 Speed tab · P3 · S `[~]`
- **Parity:** the screenshot's *Speed* tab.
- **rtorrent:** server rate history, already kept per torrent for five minutes.
- Longer per-torrent history (an hour), split from Transfer. Low priority: the Transfer tab already has five minutes.

#### B2.4 "Why isn't this downloading?" · P1 · M `[→ E30]`
- **Parity:** nothing in either client does this well; the screenshot's *Why?* tab.
- **rtorrent:** server-side rules over data the engine already has.
- Plain answers with the fix, in priority order: stopped; queued (and its position); waiting for metadata; no peers or seeds; every tracker failing (and their errors); a speed limit or the alt-speed schedule in force; the disk is full; a share limit was reached; files all set to Skip. Each answer links to the action that fixes it.

#### B2.5 Peer countries and clients · P2 · S `[ ]`
- **Parity:** qBittorrent and ruTorrent `geoip` show flags.
- **rtorrent:** server-side lookup with a MaxMind GeoLite2 database the user provides (the desktop already does this in `geoip.rs`).
- Country flag and name in the Peers tab; optional reverse DNS.

#### B2.6 Peer connection details · P3 · S `[ ]`
- Connection type (TCP or uTP), encryption, how the peer was found, and whether we are interested or choked, if rtorrent exposes them (verify the `p.*` fields).

---

## B3 Automation

All automation runs in the Go server, so it works whatever browser is open, and is configured in Settings.

#### B3.1 Share limits per torrent · P1 · M `[→ E31]`
- **Parity:** qBittorrent share limits (ratio, seeding time, inactive seeding time; action: stop, remove, remove with data, enable super seeding); ruTorrent `ratio` and `seedingtime` plugins.
- **rtorrent:** rtorrent's ratio groups cover ratio only. The server enforces time limits and the per-torrent overrides itself.
- Defaults globally (extending E26.2), per label and per torrent; actions Stop, Remove, Remove with data. Shown in the General tab and as an optional column. Private-tracker friendly: never remove before a minimum seeding time.

#### B3.2 Incomplete folder · P1 · S `[→ E31]`
- **Parity:** qBittorrent "Keep incomplete torrents in"; ruTorrent `autotools` move.
- **rtorrent:** native load directory, then the move-on-complete rule from E26.1.
- Download into a temporary folder and move to the final one (the label's folder) when finished.

#### B3.3 Watched folders · P1 · M `[→ E31]`
- **Parity:** qBittorrent monitored folders; ruTorrent `autotools` watch directories.
- **rtorrent:** the server watches folders inside the download roots and adds through the existing add path (rtorrent's own `schedule2` watch is an alternative, but then the server can't report errors).
- Several folders, each with a label, destination, start/paused and tags. Added files are moved to a `processed` subfolder or deleted. Errors appear in the notification centre.

#### B3.4 RSS feeds and download rules · P2 · L `[ ]`
- **Parity:** qBittorrent RSS reader and downloader, including the smart episode filter; ruTorrent `rss` and `rssurlrewrite`.
- **rtorrent:** none; the server fetches feeds through the existing fetcher (which already limits size and blocks private addresses).
- Feeds with refresh intervals and per-feed cookies. Rules with must-contain and must-not-contain (plain or regex), episode filters (`S01E01-S01E10`), a "smart episode filter" that skips repeats, and per-rule label, folder, tags and start state. A feed reader view and a dry-run "what would this rule match" preview. Feed history so nothing downloads twice.

#### B3.5 Automatic labels · P2 · S `[ ]`
- **Parity:** ruTorrent `autotools` auto-label; `tracklabels`.
- **rtorrent:** server rules run on add.
- Rules like "tracker matches X → label Y" or "name matches pattern → label and folder". Applied to new torrents and, on request, to existing ones.

#### B3.6 Scheduler · P2 · M `[~]`
- **Parity:** qBittorrent's alternative-speed scheduler; ruTorrent `scheduler` (per-hour modes: normal, slow, stopped, seeding only).
- **rtorrent:** server enforced, like the existing alt-speed schedule.
- Extend the weekly grid from two modes to four: full speed, alt speed, downloads paused (seeding only), and everything paused. A status-bar badge shows the current mode.

#### B3.7 Add trackers to new torrents · P3 · S `[ ]`
- **Parity:** qBittorrent "Automatically add these trackers"; ruTorrent `retrackers`.
- **rtorrent:** `d.tracker.insert` after load; skipped for private torrents.

#### B3.8 Run actions on events · P3 · M `[ ]`
- **Parity:** qBittorrent "Run external program on torrent added/finished".
- **rtorrent:** server side. Running arbitrary programs from a web UI is a security risk (`plan.md` R3), so this is **webhooks first**: an HTTP POST with the torrent's details on added, finished, errored and removed. A program hook, if ever, is set in `config.toml` only, never from the UI.

#### B3.9 Unpack archives on completion · P3 · L `[ ]`
- **Parity:** ruTorrent `unpack` (unrar and unzip after download).
- **rtorrent:** server side, running a bundled or configured extractor in a sandboxed way inside the download roots.

---

## B4 Creating and finding torrents

#### B4.1 Create .torrent · P2 · L `[ ]`
- **Parity:** qBittorrent torrent creator; ruTorrent `create`; the screenshot's *Create .torrent* button.
- **rtorrent:** none; the server hashes files inside the download roots in a background job with progress.
- Pick a file or folder (browsing the roots), trackers (tiers), web seeds, comment, source, private flag, piece size (auto by default). Download the .torrent and optionally start seeding it at once. Version 1 torrents only, since rtorrent doesn't handle v2 (see below).

#### B4.2 Search through indexers · P3 · L `[ ]`
- **Parity:** qBittorrent's search engine (Python plugins); ruTorrent `extsearch`.
- **rtorrent:** none; the server queries indexers.
- Use Torznab (Jackett or Prowlarr) rather than shipping scrapers, so Blackbird carries no site-specific code. Results table with seeders, size and indexer; add with one click. Needs a decision on whether to ship it at all.

---

## B5 Files and data

#### B5.1 Download files from the browser · P1 · M `[→ E32]`
- **Parity:** ruTorrent `data` plugin; a common reason people keep ruTorrent.
- **rtorrent:** server side, limited to the download roots (the existing path guard).
- Download a file (with HTTP range requests, so video can stream and downloads resume) or a folder as a streamed zip. From the Files tab and the row menu.

#### B5.2 Media information · P3 · S `[ ]`
- **Parity:** ruTorrent `mediainfo`.
- **rtorrent:** server runs `mediainfo` if installed; the feature hides itself otherwise.

#### B5.3 Orphaned files · P2 · M `[ ]`
- **Parity:** qbit_manage's orphan cleanup, a popular add-on.
- **rtorrent:** server compares the download roots with every torrent's files.
- List files and folders in the roots that no torrent uses, with sizes, and offer to move them to the trash folder.

#### B5.4 Free-space guard · P2 · S `[ ]`
- **Parity:** ruTorrent `diskspace` (stops downloads when space runs low).
- **rtorrent:** server watches volume usage (already measured for statistics).
- Pause new downloads below a threshold, warn in the notification centre, resume when space returns.

#### B5.5 Duplicate detection · P3 · S `[ ]`
- Warn when an added torrent's files would overwrite another torrent's data in the same folder (the path guard already refuses shared paths when deleting).

---

## B6 Network and connection

#### B6.1 Bind to a network interface or address · P2 · S `[ ]`
- **Parity:** qBittorrent "Network interface" and "Optional IP address to bind to"; needed by anyone using a VPN as a kill switch.
- **rtorrent:** native `network.bind_address.set` (exists, W-S6; verify whether it takes an interface name or only an address).
- In Settings › Connection, with a warning shown when the daemon reports a different address.

#### B6.2 IP blocklist · P2 · M `[ ]`
- **Parity:** qBittorrent IP filtering (.dat, .p2p, .p2b); ruTorrent `ipad`.
- **rtorrent:** native `ipv4_filter.load` and `ipv4_filter.add_address` (they exist, W-S6; behaviour still to check).
- Lists from a URL or a file, refreshed on a schedule, with the number of ranges loaded and peers blocked. Manual bans from the Peers tab join the same list.

#### B6.3 Proxy · P3 · S `[ ]`
- **Parity:** qBittorrent proxy settings.
- **rtorrent:** native `network.proxy_address.set` and `network.http.proxy_address.set` (they exist, W-S6) for peer and tracker/HTTP traffic.

#### B6.4 Port forwarding help · P3 · S `[ ]`
- **Parity:** qBittorrent UPnP / NAT-PMP.
- **rtorrent:** none (see below). Instead, document router and VPN port forwarding, and pair it with the port check (B9.3).

#### B6.5 Every rtorrent setting · P3 · M `[~]`
- **Parity:** qBittorrent's Advanced page.
- **rtorrent:** native.
- Settings › Advanced lists every key read-only today. Make the rest editable with types and ranges: memory and file limits, hash checking, socket buffers, tracker numwant and timeouts, DHT port, encryption options.

---

## B7 Integrations, users and access

#### B7.1 qBittorrent-compatible API · P1 · L `[→ E32]`
- **Parity:** qBittorrent Web API v2, which Sonarr, Radarr, Lidarr, Readarr, Prowlarr, Autobrr, qbit_manage, and mobile apps such as LunaSea and nzb360 support.
- **rtorrent:** server side, translating to Blackbird's own API.
- Implement the subset those tools use: auth, torrent list and properties, add, delete, pause and resume, categories (our labels), tags (B1.2), set location, and app version. Blackbird's own API stays the primary one. This is the quickest way into existing media setups; today such tools must talk to rtorrent's XML-RPC directly.

#### B7.2 API tokens · P1 · S `[ ]`
- **Parity:** qBittorrent's API key (5.x); expected by automation tools.
- **rtorrent:** server side.
- Named tokens with a scope (read-only or full), created and revoked in Settings › Account, sent as a bearer header and exempt from CSRF. B7.1 and webhooks need them.

#### B7.3 Users and roles · P2 · L `[~]`
- **Parity:** ruTorrent's per-user setups; qBittorrent has a single user.
- **rtorrent:** server side; `plan.md` Q8 left a role field for this.
- Admin and read-only roles first; then users limited to their own labels, each seeing only their torrents and folders.

#### B7.4 Single sign-on and two-factor · P3 · M `[~]`
- **Parity:** neither client; common in self-hosting.
- **rtorrent:** server side. A trusted proxy header already exists; add OpenID Connect and TOTP two-factor for local accounts.

#### B7.5 Several daemons per server · P3 · XL `[ ]`
- **Parity:** ruTorrent is per-daemon; Flood and some forks manage several.
- **rtorrent:** server side; `plan.md` Q3 keyed the data model by daemon id for this.
- A daemon picker in the top bar and a combined view across daemons.

---

## B8 Interface

#### B8.1 Light theme · P2 · M `[ ]`
- **Parity:** both clients offer light and dark themes.
- **rtorrent:** none needed.
- A light palette generated from `design/tokens.json` with its own contrast checks, plus "follow the system".

#### B8.2 Notification centre · P2 · M `[~]`
- **Parity:** the screenshot's bell; qBittorrent's log window.
- **rtorrent:** the engine's event log.
- A bell with an unread count and a panel listing finished downloads, errors, moves, automation actions (B3) and failed feeds. Browser notifications (E21.5) stay as the push side.

#### B8.3 Column chooser and density · P2 · S `[~]`
- Columns can be chosen from the header's menu today. Add the screenshot's columns button, a compact and comfortable row density, and the remaining qBittorrent columns (seeding time, last activity, share limits, availability, total size, tags, throttle group).

#### B8.4 Phone layout · P2 · L `[ ]`
- **Parity:** ruTorrent's mobile plugin; qBittorrent's alternative WebUIs.
- **rtorrent:** none needed.
- A list-and-detail layout below 600px with the most common actions. Out of scope for 2.0 (`plan.md` §1).

#### B8.5 Installable app · P3 · S `[ ]`
- A web app manifest and icon (the Blackbird icon) so the console installs on phones and desktops.

#### B8.6 Translations · P2 · M `[ ]`
- **Parity:** both clients ship dozens of languages.
- A string catalogue for the web console shared in spirit with the desktop's (E11.3), dates and numbers in the user's locale, and a contributor guide.

#### B8.7 Decimal or binary units · P3 · S `[ ]`
- The console shows MiB and GiB; the Blackbird screenshot and qBittorrent's default show MB and GB. A preference in Settings › Interface.

#### B8.8 Custom shortcuts · P3 · S `[ ]`
- Rebind any shortcut in Settings › Interface; the `?` overlay shows the current bindings.

#### B8.9 Status bar details · P3 · S `[~]`
- **Parity:** the screenshot's status bar.
- Show the speed limits in force next to the rates, the scheduler mode (B3.6), port status (B9.3) and daemon uptime.

---

## B9 Statistics and monitoring

#### B9.1 History · P2 · M `[ ]`
- **Parity:** ruTorrent `history`; the screenshot's *History* view.
- **rtorrent:** server side; rtorrent forgets removed torrents.
- A searchable record of added, finished and removed torrents (name, size, ratio, dates, who removed it), kept for a configurable time.

#### B9.2 All-time totals and traffic by tracker · P2 · M `[ ]`
- **Parity:** qBittorrent's statistics window (all-time upload and download); ruTorrent `trafic` (traffic per tracker, by day, month and year).
- **rtorrent:** server side; rtorrent counts only since it started.
- Persist totals across daemon restarts, and chart traffic by tracker and label over time on the statistics page.

#### B9.3 Port check · P1 · S `[→ E32]`
- **Parity:** ruTorrent `check_port`; the screenshot's "Port … unverified".
- **rtorrent:** server side, using an external checker or, better, a connectivity hint from incoming peers (any incoming connection proves the port is open, without contacting a third party).
- The status bar shows open, closed or unknown, with a link to the help in B6.4.

#### B9.4 Prometheus metrics · P3 · S `[~]`
- `/metrics` exists for the server. Add per-daemon transfer, torrent counts by status, disk usage and automation counters, with an example Grafana dashboard.

---

## What rtorrent can't do

Some qBittorrent features depend on libtorrent-rasterbar, the engine qBittorrent uses. rtorrent uses a different library (libtorrent by rakshasa) that lacks them. Blackbird should explain these limits honestly rather than imitate them. Each needs confirming against rtorrent 0.15 before it is called final.

| Feature | Why not | What Blackbird does instead |
|---|---|---|
| Sequential download | No sequential mode (`plan.md` Q4) | First and last pieces first, if supported (B1.7) |
| Remove or edit a tracker | rtorrent can only add and enable/disable | Disable, and "replace" by adding plus disabling (B1.9) |
| Version 2 and hybrid torrents (BEP 52) | Not supported by rtorrent's libtorrent | Create version 1 torrents only (B4.1); explain on add |
| UPnP and NAT-PMP | Not in rtorrent | Port check and forwarding help (B9.3, B6.4) |
| Local peer discovery, I2P, web seeds | Not in rtorrent | None; documented |
| Super seeding | Not in rtorrent | None; documented |
| Anonymous mode | Not in rtorrent | Proxy and interface binding (B6.1, B6.3) |
| Embedded tracker | Not in rtorrent | None; out of scope |

---

## Graduating an item

When an item is picked up:

1. Write an epic in `plan.md` §7 under a new milestone (or the next one that fits), using the plan's story format: `Depends`, `Area`, acceptance criteria as checkboxes, and `Verify`.
2. Anything marked *verify* gets a spike story first, run against the Docker rtorrent 0.15 harness, with findings recorded in `docs/field-mapping.md` or a new `docs/spec/` page.
3. Behaviour both clients rely on (tags, share limits, watched folders) gets a `docs/spec/` page before code, as `plan.md` §0 rule 7 requires.
4. Mark the item here `[→ E28]` (with the epic number) and leave it in place; don't delete backlog items. Drop items with `[-]` and a one-line reason.
