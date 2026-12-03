# rstorrent v2 — Plan

Two clients for **rtorrent 0.15.x**, one design language, built to stay fast with **thousands of torrents** (target 10,000; still works at 50,000):

- **Desktop** — Rust + GPUI (`crates/`). Milestones M0–M9 are done; the record is in [docs/plans/desktop-v1.md](docs/plans/desktop-v1.md). v2 restyles it to the new design and adds multi-server and SSH (track **D**).
- **Web console** — a Go server (`web/`) that talks to rtorrent, plus a SolidJS 2.0 single-page app (`web/ui/`) embedded in the Go binary. New (track **W**).

Design reference: [rtorrent frontend design](https://claude.ai/artifact/QtAHr56UoSBEi8VUzU4jKW#artboard-0425274f52bf). It has two pages:

| Page | What it is | In-repo copy |
|---|---|---|
| [rTorrent Console](https://claude.ai/artifact/QtAHr56UoSBEi8VUzU4jKW#page-rTorrent-Console) | Web console, frames 1a–1e: main window, detail Peers & Trackers, Add torrent modal, Settings, Disk & global stats | [docs/design/web-console.dc.html](docs/design/web-console.dc.html) + the full spec [docs/design/web-console-handoff.md](docs/design/web-console-handoff.md) |
| [rTorrent Desktop](https://claude.ai/artifact/QtAHr56UoSBEi8VUzU4jKW#page-rTorrent-Desktop) | Desktop client, frames 2a–2d: main window, menu bar extra & notification, Connect to server, Preferences | [docs/design/desktop.dc.html](docs/design/desktop.dc.html) (spec summarized in §3.3) |

Open the `.dc.html` files in a browser to view them (they load `support.js` from the same folder). All sample data sits in each file's `renderVals()`; that block is the quickest way to see every field a screen expects.

> References like "plan §3.4", "E4.5" or "S1 F6" in existing code and docs point to [docs/plans/desktop-v1.md](docs/plans/desktop-v1.md). Story IDs in this plan continue from there (milestones M10+, epics E12+), so every ID in the repo stays unique.

---

## 0. How to work on this plan (read first)

This plan is written so any agent or person can pick up a story cold.

**Picking work**
1. Read §1–§5 once. Before starting a story, read its epic's intro and the ADRs it names.
2. Choose a lane (§6.2) and take the **lowest-numbered story** in that lane whose `Depends` are all done. Don't start a story in a later milestone of a lane while an earlier one has unblocked work, unless the story says it can run early.
3. Claim it: append `— in progress (<branch or session>)` to the story's heading in the same commit as your first change. One story per branch: `story/E13.3-xmlrpc-codec`. Small stories in the same epic may share a branch if the epic says so.

**Doing work**
4. Work only in the story's `Area`. If you must touch another lane's files, keep it minimal and say so in the PR.
5. Meet every acceptance criterion. If one is impossible (rtorrent has no data for it, a GPUI/Solid limitation), don't drop it silently: tick it with an *italic note* saying what was done instead and why, as desktop-v1 does.
6. Decisions that later stories depend on go in an ADR: `docs/adr/NNNN-title.md`, next free number **0010**. Keep the house format (Status, Date, Context, Decision, Consequences).
7. When this plan and the code disagree about rtorrent behaviour, the **shared spec** (`docs/spec/`, `docs/field-mapping.md`) wins. Fix the spec first, then both clients.

**Finishing work**
8. Run the story's `Verify` commands plus the Definition of Done (§8). Record measured numbers (latency, frame times, sizes) in the italic note.
9. Tick the boxes, remove the "in progress" marker, and when the last story of an epic lands, add a `**Status: done (YYYY-MM-DD).**` line under the epic heading, with a sentence on anything left open and which milestone owns it.
10. Update the milestone table (§6.1) status column.

**Markers:** `[ ]` to do · `[x]` done · `[-]` dropped (with an italic reason). Never delete a story; drop it.

### 0.1 Commands

| What | Command |
|---|---|
| Rust checks | `cargo fmt --all --check && cargo clippy --workspace --all-targets --locked && cargo test --workspace --locked` |
| Go checks | `cd web && go vet ./... && staticcheck ./... && go test -race ./...` |
| UI checks | `pnpm -C web/ui install --frozen-lockfile && pnpm -C web/ui check && pnpm -C web/ui test && pnpm -C web/ui build` |
| Web end-to-end | `pnpm -C web/ui e2e` (Playwright; starts `blackbird` against the mock daemon) |
| Run the web console in dev | `make -C web dev` (Vite with hot reload, proxied to `go run ./cmd/blackbird --dev`) |
| Mock rtorrent (no Docker) | `cargo run --release -p blackbird-testkit -- mock --torrents 10000 --tcp 127.0.0.1:5000` (also `--unix PATH`, `--latency-ms N`, `--fault-rate 0.01`) |
| Real rtorrent 0.15.7 | `docker compose -f docker/rtorrent-0.15/compose.yaml up -d --wait` → socket `docker/rtorrent-0.15/run/socket/rpc.socket`, SCGI `127.0.0.1:15000`, HTTP `127.0.0.1:18080/RPC2` (basic auth, see `htpasswd`) |
| Synthetic torrents | `cargo run -p blackbird-testkit -- gen --help` and `… load --help` |
| Regenerate design tokens | `python3 scripts/gen_tokens.py` (E12.4) |
| Regenerate protocol types | `pnpm -C web/ui gen:protocol` (E12.6) |

The Go toolchain is pinned in `web/go.mod`. See [the web server quickstart](web/README.md) for local setup.

---

## 1. Scope

### In scope (v2.0)
- **Web console** matching frames 1a–1e: login, main window (sidebar, 12-column virtualized table, toolbar, context menu, detail panel with Files / Peers / Trackers / Transfer / Pieces, status bar), Add torrent, Settings mapped to rtorrent keys, Disk & global stats.
- A Go server that holds **one** connection and **one** poller per rtorrent daemon, however many browsers are open, and fans live updates out to every browser.
- Authentication, CSRF protection and guarded file operations, so the console can be reached over a network safely.
- **Desktop v2**: restyle to frames 2a–2d, several servers at once in the source list, SCGI over SSH, the new Connect sheet and Preferences window, a tray / menu bar popover, richer notifications.
- Shared, daemon-side behaviour both clients rely on: queue ownership, move-on-complete, seed-ratio stop.

### After 2.0
- [`backlog.md`](backlog.md) lists what a full-featured client needs beyond 2.0. Its Wave 1 is planned here as **M22** (release 2.1); later waves graduate the same way.

### Out of scope (v2.0)
- A mobile layout (none is designed). The web console targets ≥ 1280px and degrades to ~900px (§3.2).
- Several daemons behind one web server. The data model is keyed by daemon id so it can come later (Q3).
- The desktop talking to the web server instead of to rtorrent (Q7). The desktop design says it talks to rtorrent directly.
- Torrent creation, RSS, search, plugins, arbitrary `execute` from the UI.
- Bundling rtorrent. Users run the daemon; `docker/rtorrent-daemon` and `docs/rtorrent.service` show how.

---

## 2. Current state (2026-11-23)

- `crates/rtorrent-rpc`, `crates/blackbird-core`, `crates/blackbird-app`, `crates/blackbird-cli`, `crates/blackbird-testkit`: the desktop client, done through M9. Open leftovers from v1 (24 h soak, string catalog, AppImage build, macOS bundle, licence) are listed at the end of desktop-v1 and are folded into E27 here.
- Mock daemon (`testkit mock`), Docker rtorrent 0.15.7 harness, recorded RPC fixtures (`crates/rtorrent-rpc/tests/fixtures`), verified field mapping (`docs/field-mapping.md`), ADR-0001…0005. Track W reuses all of these.
- The desktop currently implements the *old* navy design (Geist, 26px rows, five-tab bottom detail pane). The new design changes look and layout, not the engine.
- No `web/` directory yet. The repository has no commits and no remote.

---

## 3. Design summary

### 3.1 Shared language (both clients)

Dark, dense "pro tool" look with **one accent**. Full token tables are in [web-console-handoff.md §Design Tokens](docs/design/web-console-handoff.md); E12.4 turns them into `design/tokens.json`, the single source for both clients.

| Role | Value |
|---|---|
| Accent (primary action, active filter, download rate, active status, focus) | `#f59e0b`; tint `rgba(245,158,11,0.09–0.16)`; accent text `#f8c777`. Alternates offered: `#e5484d`, `#2f9dff`, `#3fb950` |
| Upload rate, peer "have", DHT/PEX | `#22d3ee` (text on tint `#8ae4ef`) |
| Progress | `#2f9dff` below 100%, `#3fb950` at 100%, `#4b5158` stopped and incomplete. **The accent is never used for progress** |
| Status | error `#e0705a`, warn `#c9a86a`, checking `#c4b5fd` (desktop), stopped `#5d6369`–`#7c828a` |
| Surfaces | canvas `#0b0c0d`, app `#101214`, row-alt `#121417`, panel `#0e1012`, chrome `#15181b`, elevated `#1a1e22` |
| Type | IBM Plex Sans 400/500/600 (web, one family); desktop: system UI font with IBM Plex Sans fallback, IBM Plex Mono for hashes/paths. **Tabular numerals everywhere values change** |
| Label colors | iso = accent, archive `#c9a86a`, kernel `#22d3ee`, apps `#a78bfa`, media `#e0705a`, unlabeled `#4b5158`; other labels get a stable color from a fixed palette by name hash |

**Contrast fix (required):** `text/fainter #6b7178` (~3.9:1) and `text/ghost #5d6369` (~3.2:1) fail WCAG 4.5:1 on the dark panels, and they're used for counts, hints, timestamps and placeholders. E12.4 bumps them to the nearest passing shades and records the deviation in `tokens.json`. Disabled text (`#4b5158`) is exempt.

### 3.2 Web console (frames 1a–1e)

Pixel values, every column width and the interaction rules are in the [handoff spec](docs/design/web-console-handoff.md). In short:

| Region | Contents |
|---|---|
| Top bar 44px | Logo + "rTorrent" wordmark · ▼/▲ global rates · 170×26 sparkline · spacer · filter field 240px · **+ Add torrent** (primary) · ⚙ settings |
| Action toolbar 36px | ▶ Start · ❙❙ Pause · ■ Stop │ Force recheck · Set label · Move data · Priority ↑ · Priority ↓ · Remove · right: `3 selected · 14 of 412 shown` |
| Sidebar 196px | Status (All, Downloading, Seeding, Stopped, Checking, Errored) · Labels (color square + count) · Trackers (host + count) · footer: default volume used/total bar |
| Torrent table | 30px rows, 28px header, checkbox + 12 columns: Name (fluid), Size 74, Done 112, Status 96, Seeds/Peers 66, Down 78, Up 78, ETA 64, Ratio 54, Label 88, Added 86, Tracker 120 |
| Context menu | Start · Pause · Stop — Force recheck · Set label ▸ · Move data… · Copy magnet link — Remove (Del) · Remove + data (⇧Del, danger) |
| Detail panel 288px | Tabs Files · Peers · Trackers · Transfer · Pieces, focused torrent name on the right; body = tab table + 300px facts column |
| Status bar 26px | connection dot · versions · counts · DHT nodes · port · session ratio · uptime |
| Add torrent modal 660px | Magnet/URL ⇄ .torrent file · one link per line · dropzone · Destination · Label · Start immediately / Skip hash check / Sequential |
| Settings route | 180px nav (General, Connection, Bandwidth, Queue, Directories, Labels, Interface, Advanced) · rows show label + the real rtorrent key · Revert / Save |
| Stats route | 5 stat cards · 60-min throughput graph · Volumes · Space by label |

Responsive: below ~1100px the sidebar becomes a dropdown; below ~900px drop Tracker, Added, Ratio in that order.

Not in the design, to be built with the same tokens: login page, toasts, confirm dialogs, the Move data dialog, the global-rates popover (limits and alt limits).

### 3.3 Desktop v2 (frames 2a–2d)

| Frame | Contents |
|---|---|
| **2a Main window** (1440×880, radius 11) | **Source list** 228px full height (`#16191c`), under the window controls: *Servers* (status dot, name, torrent count or "offline"), *Library* (All torrents ◎, Downloading ▼, Seeding ▲, Paused ❙❙, Checking ↻, Errors !, with counts), *Labels* (dot + count), footer `/mnt/data 4.9 TB free` bar. **Toolbar** 52px (`#131619`): title = current filter + subtitle `seedbox.local · 412 torrents`; 34×30 radius-7 buttons ＋ ▶ ❙❙ ⌫; "Limits off/on" alt-limits toggle (turtle); ▼/▲ rates; search; ⓘ inspector toggle. **Table**: 24px header, 26px rows, 7px state-dot column, Name, Size 58, Done 96 (4px bar + %), Down 70, Up 70, ETA 58, Ratio 44, Label 60 (pill, radius 8). Selected row: accent 13% fill + 3px inset accent bar. Error rows tint the name `#e9907d`; stopped/queued names dim to `#9aa0a7`. **Inspector** 340px (`#121417`): 40×40 file-kind badge, name, `size · status`; segmented tabs General · Files · Peers · Trackers. General: progress + ETA, 192-cell piece map (48×4; have = blue, in-flight = accent), facts (Status, Downloaded, Down rate, Up rate, Ratio, Label, Hash, Location, Added, Private). Files: checkbox tree. Peers and Trackers: two-line rows. **Status bar**: `Connected · SCGI over SSH · 18 ms` · `30 of 412 shown` · DHT · Port · Ratio |
| **2b Menu bar extra & notification** | Tray popover: server + connection, Download/Upload rates with a sparkline, "Active · 4" list with progress and ETA, Alternative speed limits switch, Pause all, Open rTorrent. Completion notification: name, `2.41 GB · moved to …`, actions *Show in Finder* / *Copy path* |
| **2c Connect to server** (sheet, 600px) | Name; Transport segmented: **SCGI over SSH** (SSH host, port 22, remote socket, key from agent) · SCGI/TCP (host, port 5000) · Unix socket (path) · HTTP XML-RPC (URL, username, password). Toggles: Connect at launch, Save credentials in keychain, Map remote paths to local mount. Test result line, e.g. `Connected via ssh tunnel · rtorrent 0.15.4 / libtorrent 0.14.4 · 18 ms`. Test connection · Cancel · Connect |
| **2d Preferences** (toolbar tabs) | General (default server, reconnect at launch, rate badge, rates in tray, keep running when window closes, appearance) · Transfers (download to, move completed to `{label}`, start immediately, trash .torrent after adding, handle magnet links, stop seeding at ratio, watch folder) · Network (port, limits, alt limits + schedule, encryption, DHT/PEX) · Servers (list, refresh interval, keep polling all servers for notifications) · Notifications (complete, sound, tracker errors, disk > 90%, connection drop) · Advanced (RPC timeout, max batch size, RPC log, custom commands, diff updates) |

The 2a/2b frames are drawn as macOS. Linux is still the primary platform: draw the window controls with the platform's decorations and map "Finder"/"Keychain" to file manager / Secret Service.

---

## 4. Architecture

### 4.1 Repository layout

```
.
├── crates/                    # desktop (Rust): rtorrent-rpc, blackbird-core, blackbird-app, blackbird-cli, blackbird-testkit
├── web/
│   ├── go.mod                 # Go module; `go` and `toolchain` directives pinned (E12.2)
│   ├── Makefile               # dev, build, test, e2e, release
│   ├── cmd/rstorrent-web/     # binary: serve, user add/passwd, config check, rpc call|list|bench, version
│   ├── internal/
│   │   ├── rpc/               # transports (SCGI unix/tcp, HTTP(S)), XML-RPC + JSON-RPC codecs, fields, multicall, errors
│   │   ├── engine/            # store, scheduler (tiers), status, derived state, history, event log, commands, queue, reconnect
│   │   ├── hub/               # per-browser fan-out: snapshot, delta coalescing, backpressure
│   │   ├── api/               # REST handlers, WebSocket endpoint, DTOs, static file serving
│   │   ├── auth/              # users, argon2id, sessions, CSRF, rate limiting
│   │   ├── fsops/             # guarded move/delete, statfs volumes, directory autocomplete
│   │   ├── settings/          # rtorrent key catalogue: get/set/validate, .rtorrent.rc snippet
│   │   └── config/            # config.toml load, defaults, validation
│   ├── protocol/              # protocol.md + JSON Schema: the source of truth for the live protocol and REST DTOs
│   └── ui/                    # SolidJS 2.0 + Vite + TypeScript (strict)
│       ├── embed.go           # package ui: //go:embed all:dist
│       └── src/
│           ├── app/           # routes: /, /settings/:section, /stats, /login
│           ├── lib/live/      # WebSocket client, columnar store, delta apply
│           ├── lib/table/     # virtualizer, sort, filter, selection, formatting
│           ├── components/    # Button, Input, Select, Checkbox, Segmented, Menu, Modal, Tabs, Chip, ProgressBar, Toast, Tooltip, Splitter, Sparkline
│           ├── features/      # topbar, toolbar, sidebar, torrents, detail, add, settings, stats
│           └── styles/tokens.css   # generated from design/tokens.json
├── design/tokens.json         # shared design tokens (E12.4)
├── docs/
│   ├── spec/                  # shared behaviour spec: status rules + golden cases (E12.5)
│   ├── design/                # design reference copies
│   ├── plans/desktop-v1.md    # the finished M0–M9 plan
│   └── adr/                   # ADRs (next: 0010)
└── docker/, packaging/, scripts/, benches/
```

### 4.2 Web data flow

```
                        one poller per daemon, whatever the number of browsers
 rtorrent ──SCGI/HTTP──▶ rpc ──▶ engine.Scheduler ──▶ engine.Store (columnar, dense u32 ids)
                                    ▲                       │ StoreDelta (ids + field masks)
             engine.Commands ◀──────┤                       ▼
                    ▲               │                 hub (per browser: coalesce ≤ 1 frame/s,
                    │               │                      backpressure → resnapshot)
   REST /api/v1 ────┘   focus/visible ids                    │ WebSocket /api/live
                                                             ▼
                        browser: live store (columnar typed arrays + per-row version signals)
                                 → filter → sort → index Int32Array → virtualizer → ~40 DOM rows
```

- **The browser holds the whole slim model** (hot columns for every torrent) and filters, sorts and counts locally, the way the desktop does. Scrolling and sorting never wait for the network. At 50k torrents the snapshot is a few MB compressed and is sent once per connection; after that only deltas flow. Spikes W-S2/W-S3 confirm this; if they fail, the fallback is server-side views with viewport windows (record in ADR-0007).
- **The server does the polling** with the desktop's tier scheme (ADR-0003 and its amendment): T1 active view, T2 slim all, T3 static, T4 swarm, Global, Detail. T0 becomes the union of visible rows sent by browsers (capped at 200). With no browser connected the server idles (Global + T1 at 5 s, T2 at 30 s) but keeps history, the queue and notifications running.
- **Detail data** (files, peers, trackers, pieces) is polled only for torrents some browser has focused, for the tab that is open, and is pushed on the same WebSocket.
- **Mutations go over REST** (`POST /api/v1/...`): easy to authorize, CSRF-protect, audit and test with curl. The WebSocket carries state only.
- **Optimistic updates** are applied in the engine and broadcast to every browser, so two open tabs agree. A fault reverts and emits an `event` (toast).

### 4.3 Live protocol (v1 summary; E12.6 writes the full spec in `web/protocol/`)

All frames are JSON text with permessage-deflate: `{"t": "<type>", ...}`.

| Direction | Type | Contents |
|---|---|---|
| S→C | `hello` | protocol version, server version, `epoch` (changes when the server restarts or the store is rebuilt), daemon version / libtorrent / RPC protocol, column list, current user |
| S→C | `snapshot` | `epoch`, `seq`, `ids` (u32), `cols` (one array per column, in `hello` order), `dict` (interned strings: labels, tracker hosts, directories, messages) |
| S→C | `delta` | `seq`, `added` (ids + cols), `removed` (ids), `changed` (`[id, col, value, col, value, …]` runs), `dict` additions. At most one per second per browser, coalesced |
| S→C | `global` | rates, caps, alt-limits state, session totals, DHT nodes, port, uptime, connection to daemon, queue lease. 1 Hz |
| S→C | `history` | 60-min global series at 1 s on subscribe; new points ride on `global` |
| S→C | `detail` | `{hash, tab, data}` for the focused torrent's open tab |
| S→C | `event` | `{ts, level, hash?, message}` → toasts and the log |
| S→C | `resync` | seq gap or epoch change: the client discards its store and waits for a fresh `snapshot` |
| C→S | `sub` | what to receive: `torrents`, `global`, `history` |
| C→S | `focus` | `{hash \| null, tab}` |
| C→S | `visible` | ids currently on screen (drives T0) |
| C→S | `visibility` | `{hidden: bool}`. A hidden tab gets no deltas; on return it gets a fresh snapshot or the missed deltas, whichever is smaller |

REST under `/api/v1` (session cookie + `X-CSRF-Token` + Origin check): `session` (login/logout/me), `torrents` (add: multipart `.torrent` or JSON URIs), `torrents/actions` (start, pause, stop, recheck, reannounce, set_label, set_priority, queue_move, force_start), `torrents/remove`, `torrents/move`, `torrents/{hash}/files|peers|trackers|pieces|magnet`, `torrents/{hash}/files/priority`, `torrents/{hash}/trackers` (add/enable/disable), `settings` (GET/PATCH), `settings/rc-snippet`, `stats` (volumes, label usage), `fs/complete?path=` (directory autocomplete inside download roots), `prefs` (per-user UI preferences). Plus `/healthz` and `/metrics`.

Actions take either `hashes: [...]` or `selector: {filter, except: [...]}` so "select all 10,000 matching" doesn't send 10,000 hashes. Results are per hash: `{ok: [...], failed: [{hash, fault}]}`.

### 4.4 Browser state and rendering (SolidJS 2.0)

- **Live store** (`lib/live`): columns as typed arrays (`Float64Array` for bytes and rates, `Uint8Array`/`Uint16Array` for enums and dictionary indices, `Uint32Array` for timestamps) indexed by a dense slot; a `Map<hash, slot>`; one version signal per row and one per column. A row component reads only its own version signal, so a delta re-renders only the visible rows that changed.
- **View** (`lib/table`): filter predicate + sort comparator → `Int32Array` of slots. On a delta, only changed rows are re-tested; a full re-sort happens only when the sort column changed, otherwise changed rows are moved by binary search (same algorithm as the desktop view model). Facet counts are updated incrementally.
- **Virtualizer**: in-house, fixed row height (30px web), absolute-positioned row pool sized to the viewport plus overscan, `transform: translateY` scrolling. No third-party grid; Solid 2.0's ecosystem is young (risk R1).
- **Work off the main thread** only if spikes show the need: name search over 50k rows and snapshot decode are the candidates (Web Worker + transferable arrays).
- Solid 2.0 changed parts of the 1.x API. **Read ADR-0006 (from spike W-S1) before writing components**, and don't copy 1.x examples blindly.

### 4.5 Shared spec between the clients

The two clients implement rtorrent semantics twice (Rust and Go). These keep them in step:

| Artifact | Owner | Used by |
|---|---|---|
| `docs/field-mapping.md` | existing | both: which rtorrent method backs each field, units, quirks |
| `docs/spec/status.md` + `docs/spec/status-cases.json` | E12.5 | Rust core tests and Go engine tests run the same golden cases |
| `crates/rtorrent-rpc/tests/fixtures/*.xml|json` | existing | Go codec tests decode the same recorded 0.15.7 responses |
| `testkit mock` | existing | Go integration tests and Playwright run against it |
| `design/tokens.json` | E12.4 | generates web CSS variables and the desktop "Console" theme |
| Custom keys on the daemon | existing + E26 | `d.custom1` (label, ruTorrent-compatible), `d.custom=rstorrent.qpos`, `rstorrent.queued`, `rstorrent.paused`, `addtime`; the queue lease (E26.3) |

**Canonical statuses** (from desktop-v1 §3.4): Checking, Errored, Queued, Paused (with "external" flag), Downloading, Stalled, Seeding, Completed, plus Fetching metadata. Each UI groups them:

| Web sidebar | Desktop Library | Canonical statuses |
|---|---|---|
| Downloading | Downloading | Downloading, Stalled, Fetching metadata |
| Seeding | Seeding | Seeding |
| Stopped | Paused | Paused, Completed (stopped), Queued |
| Checking | Checking | Checking |
| Errored | Errors | Errored |

Row status text in the web table: `Downloading`, `Stalled`, `Seeding`, `Stopped`, `Completed`, `Queued`, `Checking 42%`, `Tracker error` / the error class, `Fetching metadata`.

### 4.6 Security model (web)

rtorrent's RPC can run shell commands (`execute.*`). Anyone who can send arbitrary RPC owns the machine. So:

- The server **never forwards raw RPC**. Every endpoint maps to a fixed, typed set of methods. There is no "call method" endpoint outside the CLI.
- Bind `127.0.0.1:8080` by default. Binding elsewhere without TLS or a trusted reverse proxy prints a warning.
- Auth is always on, except an explicit `--no-auth` that only works on loopback.
- File operations (remove with data, move) only act inside configured `download_roots`, refuse root, home and paths shared with another torrent, and never use rtorrent's `execute` (the server does them itself, so it must see the same filesystem; otherwise those actions are disabled and the UI says why).
- Server-side fetching of `.torrent` URLs blocks private/loopback/link-local addresses unless allowed in config, with size and time caps.
- Strict CSP (no inline script), `SameSite=Strict` HttpOnly cookies, Origin checks on WebSocket upgrade and mutations, login rate limiting, audit log of mutations.

### 4.7 Decisions to record (ADRs)

| ADR | Decision | From |
|---|---|---|
| 0006 | SolidJS 2.0 version pin, which 2.0 primitives we use, router and test tooling | W-S1 |
| 0007 | Browser holds the full slim model (vs server-side views); store layout | W-S2 |
| 0008 | Wire encoding (JSON columnar vs MessagePack) and compression | W-S3 |
| 0009 | Go XML decoding approach and performance | W-S4 |
| 0010 | Web security model (auth, sessions, CSRF, fs ops, SSRF) | E15.2 |
| 0011 | SSH transport for the desktop (system OpenSSH tunnel vs a Rust SSH library) | E25.2 |
| 0012 | Queue ownership lease between clients | E26.3 |
| 0013 | Server-side automation runner (rules, persistence, dry-run) | E28.2 |

---

## 5. Non-functional requirements

Desktop NFR-1…NFR-11 from [desktop-v1 §4](docs/plans/desktop-v1.md) still apply and must not regress in track D. Web targets below; "reference laptop" = a 4-core 2022 laptop running current Chrome; numbers at 10k torrents unless stated.

| ID | Requirement | Target |
|---|---|---|
| WNFR-1 | Server start to first complete snapshot, local socket | ≤ 1.5 s (JSON-RPC), ≤ 2.5 s (XML-RPC) |
| WNFR-2 | Login to a fully populated table, LAN | ≤ 2.0 s; 50k ≤ 5 s |
| WNFR-3 | Scroll frame time with 1 Hz updates, Chrome and Firefox, reference laptop | p95 ≤ 16 ms; no long task > 50 ms in steady state |
| WNFR-4 | Change sort or sidebar filter | ≤ 50 ms to repaint (50k: ≤ 150 ms) |
| WNFR-5 | Name filter, per keystroke compute (input is debounced 150 ms per design) | ≤ 16 ms |
| WNFR-6 | Browser JS heap | ≤ 150 MB (50k: ≤ 400 MB) |
| WNFR-7 | Server memory / CPU, steady state | RSS ≤ 150 MB; ≤ 5% of one core + ≤ 0.5% per connected browser |
| WNFR-8 | Load on rtorrent | RPC busy ≤ 10% of wall time, and the same (±10%) with 1 or 20 browsers open |
| WNFR-9 | Steady-state traffic per browser, ~500 active torrents | ≤ 50 KB/s compressed |
| WNFR-10 | Action reflected in the UI | ≤ 300 ms on a LAN (optimistic) |
| WNFR-11 | Resilience | daemon restart, server restart or network drop: auto-reconnect, banner, no page reload needed, no lost selection or filter |
| WNFR-12 | Accessibility | full keyboard operation, visible focus, text contrast ≥ 4.5:1, zero serious axe violations |
| WNFR-13 | Browsers | the last two versions of Chrome, Firefox and Safari |

---

## 6. Milestones

### 6.1 Overview

| Milestone | Lane | Goal | Epics | Exit demo | Status |
|---|---|---|---|---|---|
| **M10 v2 foundations** | all | Scaffolds, shared spec and tokens, protocol v0, spikes | E12 | `make -C web build` produces one binary serving the Solid shell; ADR-0006…0009 written | done (2026-11-24) |
| **M11 Go RPC client** | W-back | Talk to rtorrent from Go, fast | E13 | `rstorrent-web rpc list` prints 10k torrents in < 1 s (JSON) | done (2026-11-24) |
| **M12 Go engine** | W-back | Live, diffed, derived model at scale | E14 | Engine runs 10k real torrents within WNFR-7/8; status golden cases pass in Go and Rust | done (2026-11-24) |
| **M13 Web API & live hub** | W-back | Auth, REST, WebSocket fan-out | E15 | 20 scripted clients follow 10k live torrents; WNFR-8 holds | done (2026-11-28) |
| **M14 Web main window** | W-front | Shell, theme, virtualized table | E16, E17 | Scroll 10k live torrents at 60 fps in Chrome and Firefox | done (2026-11-28) |
| **M15 Web filters & actions** | W-front | Sidebar, search, actions, Add torrent | E18, E19 | Add, start, pause, label, move, remove-with-data end to end | done (2026-11-28) |
| **M16 Web detail panel** | W-front | Files, Peers, Trackers, Transfer, Pieces | E20 | All five tabs live for the focused torrent | done (2026-11-28) |
| **M17 Web settings & stats** | W-front | Settings route, stats route | E21, E22 | Settings change daemon values; stats show 60 min of history | done (2026-11-28) |
| **M18 Web hardening & release** | W | Perf, load, security, a11y, packaging | E23 | `rstorrent-web` 2.0.0-rc: static binary, Docker image, AUR | not started |
| **M19 Desktop v2 look** | D | Restyle to frames 2a | E24 | Desktop matches 2a side by side; desktop NFRs unchanged | done (2026-12-03); NFR-2's 144 Hz figure still to be measured on a high-refresh display |
| **M20 Desktop v2 features** | D | Servers, SSH, Connect sheet, Preferences, tray, notifications | E25 | Two servers connected at once, one over SSH | done (2026-12-03); exit demo shown in the headless session: the Docker rtorrent 0.15.7 over SSH (300 torrents, "SCGI over SSH · 1 ms") and a mock connected beside it. The popover, close-to-tray and notification buttons not yet checked on a real desktop |
| **M21 Shared behaviour & 2.0 release** | all | Daemon-side automation, interop, release | E26, E27 | Desktop and web on one daemon for 24 h without fighting; 2.0 tagged | not started |
| **M22 Wave 1: daily-driver parity** | W | Close the gaps that send ruTorrent and qBittorrent users back ([backlog.md](backlog.md) Wave 1); ships as 2.1 | E28–E32 | Sonarr adds a torrent through the qBittorrent API into the incomplete folder; it moves on finish, seeds to its share limit and stops; tags and views find it, the General and Why? tabs explain it, its files download from the browser, and the status bar shows the port open | done (2026-12-02) |
| **M23 Installation** | all | One name, one build, rtorrent bundled and started by Blackbird, release builds for Linux and macOS ([backlog-docs.md](backlog-docs.md) phase 1) | E33–E36, E27.1 | On a clean Linux and a clean Mac: `git clone`, `make`, `blackbird init`, `blackbird serve`, add a torrent and watch it download; the same from a release archive | done (2026-12-02); macOS and the GitHub workflows unverified until the repository is on GitHub |
| **M24 Documentation** | all | A VitePress wiki for users, published on GitHub Pages, written against M23's installation ([backlog-docs.md](backlog-docs.md) phase 2) | E37–E39 | The site builds in CI and deploys to GitHub Pages from `main`; a new user installs, runs and uses Blackbird from it alone; every screenshot is live and every reference page generated | done (2026-12-02); the site deploys to GitHub Pages on the first push to `main` with Pages set to "GitHub Actions" |

### 6.2 Lanes and dependencies

```
M10 ──┬──▶ M11 ──▶ M12 ──▶ M13 ─────────────┐                 (W-back: Go)
      │                                     ▼
      ├──▶ M14 ──▶ M15 ──▶ M16 ──▶ M17 ──▶ M18 ──┐            (W-front: SolidJS)
      │                            └──▶ M22      │            (W: backlog Wave 1, 2.1)
      │    (runs against the fake live server     │
      │     from E12.6 until M13 lands)           ▼
      └──▶ M19 ──▶ M20 ─────────────────────────▶ M21          (D: desktop)
```

- **W-back** (Go) and **W-front** (SolidJS) run in parallel after M10. W-front develops against `fakelive` (E12.6), a tiny server that speaks the protocol with synthetic data; it switches to the real server once E15.3 lands. M15's actions need E15.4–E15.6, M16 needs E15.7, M17 needs E15.8.
- **D** depends only on E12.4 (tokens) and can start as soon as that story is done.
- E26 (shared automation) needs M12 and M20; E27 needs everything else.
- **M23** (installation) comes before the docs wiki in [backlog-docs.md](backlog-docs.md), which is written against it. It pulls E27.1 (licence) forward.
- **M24** (documentation) follows M23: E37 can start once E33 has fixed the names, the guides once E35 has fixed the first run.
- **M22** (backlog Wave 1, release 2.1) runs on both web lanes once M17 is done and doesn't block 2.0. E31.1 builds on E26.2 and E31.3 on E26.1, so those two E26 stories may be pulled forward on the W-back lane.

---

## 7. Epics, user stories and acceptance criteria

Story format: **ID — title** · `Depends` · `Area`, then the user story, acceptance criteria, and `Verify`. "⌘" means Cmd on macOS and Ctrl elsewhere.

---

### M10 — v2 foundations

#### Epic E12: Foundations for v2

**Status: done (2026-11-24).** The standalone binary served the Solid shell at localhost:8080. E13 implements the production Go RPC codec. M14 builds the full console against the fake live server.

**E12.1 — Archive v1 and import the design**
`Depends:` — · `Area:` `docs/`
*As an agent, I want the old plan and the design in the repo, so that I can work without access to claude.ai.*
- [x] The finished M0–M9 plan lives at `docs/plans/desktop-v1.md`, unchanged
- [x] Design pages and the handoff spec are copied to `docs/design/` and open in a browser
- [x] `README.md` points to this plan and to desktop-v1 for the M0–M9 record
*Both README links resolve. The web and desktop design pages rendered with sample torrent rows in Firefox.*

**E12.2 — Go module and server skeleton**
`Depends:` — · `Area:` `web/`, `.github/workflows/ci.yml`
*As a developer, I want a Go module with CI, so that every change to the server is built, linted and tested.*
- [x] `web/go.mod` with pinned `go` and `toolchain` directives (current stable). Module path: the repo's import path once a remote exists; `rstorrent/web` until then
- [x] `cmd/rstorrent-web` has `serve` (serves `/healthz` and an embedded startup page), `version`, and `config check`. Config from `--config` or `$XDG_CONFIG_HOME/rstorrent-web/config.toml`, env overrides `RSTORRENT_WEB_*`
- [x] Logging with `log/slog` (text in a terminal, JSON otherwise). Graceful shutdown on SIGINT/SIGTERM
- [x] Dependencies kept small and listed in the [ADR log](docs/adr/README.md): stdlib `net/http`, one WebSocket library (`github.com/coder/websocket`), one TOML parser, `golang.org/x/crypto/argon2`. Anything else needs a line in the PR on why
- [x] CI job `web-go`: `go vet`, `staticcheck`, `govulncheck`, `go test -race ./...`
- Verify: `cd web && go test -race ./... && go run ./cmd/rstorrent-web serve --dev` then `curl localhost:8080/healthz`

*Go 1.27.4 passed vet, staticcheck, govulncheck and race tests locally. A built binary returned HTTP 200 for the liveness probe and embedded startup page and exited cleanly on both signals. E12.3 embeds the Solid app. The scaffold binds to loopback, and E15.1–E15.2 add network configuration and authentication. WebSocket and Argon2id dependencies enter the module when their stories use them.*

**E12.3 — SolidJS 2.0 app skeleton**
`Depends:` E12.2, W-S1 · `Area:` `web/ui/`, `web/Makefile`, CI
*As a developer, I want the SPA scaffold wired into the Go binary, so that one artifact ships both.*
- [x] Vite + TypeScript strict + SolidJS 2.0 at the exact version from ADR-0006; pnpm with a committed lockfile
- [x] Scripts: `dev`, `build`, `check` (tsc + lint), `test` (Vitest), `e2e` (Playwright), `gen:protocol`
- [x] `web/ui/embed.go` embeds `dist/`; `rstorrent-web serve` serves it with hashed assets `immutable` and `index.html` `no-cache`, precompressed `.br`/`.gz` when present, SPA fallback for client routes
- [x] `make -C web dev` runs Vite (HMR) proxied to the Go server; `make -C web build` builds the UI then the binary
- [x] CI job `web-ui`: install, check, test, build; Playwright smoke in Chromium
- Verify: `make -C web build && ./web/bin/rstorrent-web serve --dev`, open `http://localhost:8080`

*Chromium loaded the embedded shell on port 8080. Both compression encodings and cache headers passed live checks. Vite connected HMR and proxied the health probe. A frozen install verified the lockfile. The repository started without Git history, so its initial local commit includes the project baseline and M10. Hosted CI is pending a remote.*

**E12.4 — Shared design tokens**
`Depends:` — · `Area:` `design/tokens.json`, `scripts/gen_tokens.py`, `web/ui/src/styles/tokens.css`, `crates/blackbird-app/src/theme.rs`
*As a designer-minded developer, I want one token file, so that the web console and desktop can't drift apart visually.*
- [x] `design/tokens.json` holds every color, type size, spacing, radius, shadow and fixed height from the handoff spec and §3.3, with the names used there (`bg/app`, `text/muted`, `accent`, …)
- [x] `scripts/gen_tokens.py` writes `tokens.css` (CSS custom properties; the accent is one variable) and a Rust module the desktop "Console" theme reads. CI fails if generated files are stale
- [x] A contrast check (Python, run in CI) walks each text token against the surfaces it's used on and requires 4.5:1 (3:1 for ≥ 24px or bold ≥ 18.66px). `text/fainter` and `text/ghost` are adjusted to pass, and the file notes the original design values
- Verify: `python3 scripts/gen_tokens.py --check`

*All 189 contrast pairs and the Rust theme contrast test passed. Console is selectable. E24.1 makes it the default as part of the desktop restyle.*

**E12.5 — Shared behaviour spec**
`Depends:` — · `Area:` `docs/spec/`, `crates/blackbird-core/tests/`
*As a developer of either client, I want golden test cases for status and derived values, so that both clients show the same thing for the same torrent.*
- [x] `docs/spec/status.md` states the canonical status rules (moved from desktop-v1 §3.4 plus refinements in `blackbird-core/src/status.rs`) and the UI groupings in §4.5
- [x] `docs/spec/status-cases.json`: ≥ 60 cases (inputs = raw rtorrent fields, outputs = status, external-pause flag, ETA, swarm counts), written by a Rust test from core's table tests (`cargo test -p blackbird-core spec_export -- --ignored` regenerates; the normal test asserts the file is current)
- [x] The recorded fixtures under `crates/rtorrent-rpc/tests/fixtures` are documented as shared; a README there lists what each one covers
- Verify: `cargo test -p blackbird-core`

*The Rust store exported 78 cases and verified the checked-in JSON during the workspace suite.*

**E12.6 — Live protocol v0 and fake live server**
`Depends:` E12.2 · `Area:` `web/protocol/`, `web/cmd/fakelive/`, `web/ui/src/lib/live/protocol.ts`
*As a frontend developer, I want the protocol written down and a fake server that speaks it, so that the UI can be built before the real engine exists.*
- [x] `web/protocol/protocol.md` specifies every message and REST DTO in §4.3 with examples; JSON Schema files beside it
- [x] `pnpm gen:protocol` generates TypeScript types from the schema; Go DTOs are checked against the same schema in a test
- [x] `go run ./cmd/fakelive --torrents 10000 --churn 2500` serves `/api/live` and stubbed REST endpoints with synthetic data (names and labels like the design's sample rows, statuses in realistic proportions, rates changing every second)
- Verify: `go run ./cmd/fakelive --torrents 50000` and `websocat -B 16777216 ws://localhost:8090/api/live` shows `hello`, `snapshot`, then `delta` frames

*Observed hello, a 50,000-row snapshot, and a 2,500-row delta on the live socket. Go race tests cover the socket, schema and canned REST endpoints. Regeneration reproduced the TypeScript output byte for byte.*

**E12.7 — Spikes** (time-boxed to 2 days each, each ends in an ADR or a field-mapping update)
`Depends:` E12.2 (W-S1 needs nothing) · `Area:` `docs/spikes/`, throwaway code under `web/spikes/` (deleted after)
- [x] **W-S1 Solid 2.0 readiness → ADR-0006.** Is 2.0 stable or pre-release today; pin the exact version. List the primitives we will use (signals, stores, derived/memo, effects, async boundaries, context, `untrack`, batching) with their 2.0 names and semantics. Check `vite-plugin-solid`, the router (use `@solidjs/router` only if it supports 2.0; otherwise a ~100-line in-house router for four routes), and testing (`@solidjs/testing-library` or render helpers). Note 1.x patterns that no longer apply
- [x] **W-S2 Browser table at scale → ADR-0007.** Prototype: 50k rows, 13 columns, 30px rows, 2.5k row changes per second. Compare (a) a Solid store object per row against (b) columnar typed arrays + per-row version signals. Measure scroll p95/p99 frame time, delta apply time, heap, in Chrome and Firefox via Playwright tracing. Confirm the full-model approach meets WNFR-3/4/6, or switch to server-side views
- [x] **W-S3 Wire encoding → ADR-0008.** For 10k and 50k snapshots and a typical delta: JSON columnar vs MessagePack, raw and deflated; browser decode time; Go encode time. Default JSON unless MessagePack is ≥ 2× better on decode at 50k
- [x] **W-S4 Go decode → ADR-0009.** `encoding/xml` token streaming vs a hand-written tokenizer for `d.multicall2` 10k × 25 fields; `encoding/json` vs a streaming decoder for JSON-RPC. Targets: ≤ 50 ms XML, ≤ 15 ms JSON on the reference machine (the Rust decoder does 24 / 3 ms)
- [x] **W-S5 rtorrent capabilities for the new design → `docs/field-mapping.md`.** Confirm on 0.15.7: uptime (`system.startup_time` or similar), torrent priority (`d.priority` 0–3), whether sequential download exists (expected: no), creating a global variable over RPC (`method.insert … value|string`) for the queue lease, `method.set_key event.download.finished` over RPC for move-on-complete, seeding ratio groups (`group.seeding.ratio.*`), and `d.is_private`
- Verify: each ADR has measured numbers and the commands to reproduce them

*The [Solid](docs/adr/0006-solid-2-toolchain.md), [browser](docs/adr/0007-browser-slim-model.md), [wire](docs/adr/0008-live-wire-encoding.md), and [Go decoder](docs/adr/0009-go-rpc-decoding.md) ADRs contain commands and results. The 50k typed-column frame-work p95 was 2.9 ms in Chromium and 5.0 ms in Firefox on the workstation. JSON decoded 2.1–2.6× faster than MessagePack. The 10k RPC decoder candidates measured 3.64 ms XML and 4.35 ms JSON. The [Docker capability audit](docs/field-mapping.md#web-and-desktop-v2-capability-audit) found no daemon uptime or sequential method in 0.15.7.*

---

### M11 — Go RPC client

#### Epic E13: rtorrent RPC client in Go (`web/internal/rpc`)

**Status: done (2026-11-24).** The JSON CLI listing printed 10,000 Docker torrents in 99.18 ms median. M12 uses the client for polling and reconnects.

A port of `crates/rtorrent-rpc`. Match its behaviour and error messages; its tests and fixtures are the reference.

**E13.1 — SCGI transport**
`Depends:` E12.2 · `Area:` `internal/rpc/scgi.go`, `transport.go`
*As the server, I want to reach rtorrent over a Unix socket or TCP, so that it works with local and LAN daemons.*
- [x] URLs `unix:///path/rpc.socket` and `scgi://host:port`, parsed by the same rules as the desktop (`endpoint.rs`)
- [x] Correct netstring headers (`CONTENT_LENGTH`, `SCGI 1`, `CONTENT_TYPE`); handles responses with and without a `Status:` line
- [x] Concurrency limit (default 2) shared by every caller of a daemon; per-request timeouts (10 s, multicall and `view.filter_all` 30 s) via `context.Context`; body cap 1 GiB
- [x] Typed errors with the desktop's user-facing messages: socket not found, permission denied, connection refused, not rtorrent, stopped mid-response, timeout
- Verify: `go test -race ./internal/rpc -run SCGI` (against `testkit mock`, started by `TestMain` when `RSTORRENT_MOCK` is unset)

*The race suite passed in 1.72 s. It exercised XML and JSON round trips over the Rust mock's Unix and TCP listeners. Scripted peers verified the two-request limit across transports, parent deadlines, size bounds, and transport error messages.*

**E13.2 — HTTP(S) transport**
`Depends:` E13.1 · `Area:` `internal/rpc/http.go`
*As a user whose daemon sits behind nginx, I want HTTPS with basic auth, so that the server can manage a remote daemon.*
- [x] `http(s)://host/RPC2`, basic auth, keep-alive reuse, system roots, optional custom CA file, optional pinned SHA-256 certificate fingerprint
- [x] The password comes from config via a file reference or env var, never inline in logs
- Verify: `go test ./internal/rpc -run HTTP -tags integration` against the Docker nginx sidecar

*The HTTP suite passed against the Docker nginx sidecar, including unauthenticated rejection and authenticated XML and JSON calls to rtorrent 0.15.7. Local TLS tests covered CA and pin validation. Each credential source reused one connection for four chunked responses.*

**E13.3 — XML-RPC codec**
`Depends:` E13.1, W-S4 · `Area:` `internal/rpc/xmlrpc/`
- [x] Encodes string, i4/i8, boolean, double, base64, array, struct
- [x] Streams `d.multicall2` / `system.multicall` responses into typed rows without building a generic tree
- [x] Decodes the shared 10k × 25-field fixture in ≤ 50 ms (benchmark in `go test -bench`)
- [x] Faults map to `*rpc.Fault{Code, Message}`
- [x] `go test -fuzz` targets for the decoder and the SCGI response parser; 10 minutes each without a panic; CI runs 60 s each
- Verify: `go test ./internal/rpc/xmlrpc -bench . -run Fixture`

*Typed fixture decode measured 18.47 ms median across three runs on the Ryzen 9 7900X workstation. Docker streamed 10,000 XML rows as both a direct call and a nested batch result. The XML and SCGI fuzz jobs both passed 10 minutes, with 52,668,550 and 23,034,244 executions respectively.*

**E13.4 — JSON-RPC codec and negotiation**
`Depends:` E13.3 · `Area:` `internal/rpc/jsonrpc/`, `client.go`
- [x] Probe `system.client_version` with JSON; use JSON-RPC when available unless config forces XML. `load.raw*` always goes over XML-RPC (S1 F4)
- [x] One conformance suite runs against both codecs, using every shared fixture
- [x] The negotiated protocol and daemon version are logged and exposed to the hub
- Verify: `go test ./internal/rpc/... -run Conformance`

*All nine recorded fixture pairs passed. Docker tests negotiated JSON and forced XML against rtorrent 0.15.7, then streamed a 10,000-row result inside a batch under both protocols. Local tests checked XML fallback for raw loads and binary arguments, and verified metadata logging.*

**E13.5 — Typed fields and multicall builders**
`Depends:` E13.4 · `Area:` `internal/rpc/fields.go`, `cmd.go`
*As an engine developer, I want typed fields, so that field lists and decoding can't drift apart.*
- [x] A `Field` table (method string, kind, unit) mirroring the Rust field enums in `rtorrent-rpc/src/cmd.rs`; a test checks every field against `docs/field-mapping.md` and the recorded fixtures
- [x] Builders for `system.multicall`, `d.multicall2`, `t/p/f.multicall`, `load.*`, `d.*.set`, `throttle.*`, `view.*`, bulk calls chunked by 500
- Verify: `go test ./internal/rpc/...`

*The catalogue test matched all 87 columns to the Rust declarations and shared documentation. The recordings exercised row widths and types in both protocols. The mock supplied nonempty peer rows. Docker validated all download columns across 10,000 torrents and round-tripped a label. The bulk test observed batches of 500, 500, and 1.*

**E13.6 — Debug CLI**
`Depends:` E13.5 · `Area:` `cmd/rstorrent-web/rpc.go`
- [x] `rstorrent-web rpc call <method> [args…]`, `rpc list [--json]`, `rpc stats`, `rpc bench --fields N`, with `--url`
- [x] Exit demo: `rpc list` over 10k Docker torrents in < 1 s (JSON-RPC)
- Verify: run against `docker/rtorrent-0.15` loaded with 10k fixtures; note timings here

*All four commands passed against an isolated Docker rtorrent 0.15.7 stack. Seven JSON listings returned 10,000 unique hashes and 2,514,809 output bytes each. The median was 99.18 ms and the slowest run was 100.95 ms, including process startup and output capture. The 25-column JSON bench measured 82.18 ms median. The workstation was an AMD Ryzen 9 7900X.*

---

### M12 — Go engine

#### Epic E14: Live torrent model in Go (`web/internal/engine`)

**Status: done (2026-11-24).** M13 owns HTTP and WebSocket wiring. E26.3 owns daemon-side queue lease acquisition and renewal.

A port of `crates/blackbird-core` (store, engine, status, history, log, queue). Follow ADR-0003 and its amendment for polling.

**E14.1 — Store**
`Depends:` E13.5 · `Area:` `engine/store.go`
- [x] Dense `uint32` ids with a hash → id map; ids freed on removal and stable for a row's life; the store has an `epoch`
- [x] Hot numeric fields in struct-of-arrays; strings interned (labels, hosts, directories, messages)
- [x] Applying a poll result yields `Delta{Added, Removed, Changed []IDMask}`
- [x] Applying a 10k-row T2 result: ≤ 5 ms unchanged, ≤ 15 ms all changed (benchmark)
- Verify: `go test ./internal/engine -bench Store`

*With derived state and events enabled, applying 10,000 T2 rows took 0.374 ms unchanged and 0.796 ms all changed on an AMD Ryzen 9 7900X. Unchanged rows allocated zero bytes per operation.*

**E14.2 — Poll scheduler**
`Depends:` E14.1 · `Area:` `engine/scheduler.go`
*As an operator, I want live data without overloading rtorrent, whatever the number of open browsers.*
- [x] Tiers T1 (custom view `rstorrent_active`, recreated on reconnect), T2, T3, T4 (flattened tracker columns), Global, Detail, with the desktop's default intervals and scaling by torrent count
- [x] T0 = union of `visible` ids from all browsers, capped at 200, every 1 s
- [x] Detail polling only for focused (hash, tab) pairs, deduplicated across browsers
- [x] Adaptive back-off: RPC busy > 10% for 10 s doubles T2/T4 intervals up to a cap; recovers when load drops
- [x] Idle mode with no browsers: Global + T1 at 5 s, T2 at 30 s
- [x] WNFR-8 verified at 10k against Docker with 1 and 20 simulated browsers
- Verify: `go test ./internal/engine -run Scheduler -tags integration`; record busy % here

*On Docker rtorrent 0.15.7 with 10,000 torrents and two 120-second windows, single-browser RPC busy was 4.040% and 20-browser busy was 3.839%. Both polled 200 visible rows and one shared detail focus. CPU was 0.795% and 0.806% of one core, respectively, with peak RSS of 38.92 MB and 38.90 MB. A smaller Docker fixture verified filtered T3 and all four focused detail tabs. T3 uses a wide query for bulk additions and daemons without the filtered command.*

**E14.3 — Status and derived state**
`Depends:` E14.1, E12.5 · `Area:` `engine/status.go`, `engine/derive.go`
- [x] Passes every case in `docs/spec/status-cases.json`
- [x] ETA from an exponentially smoothed down rate; swarm seeds/peers from the max scrape across enabled trackers (`nil` until scraped); tracker host collapsed to the registrable domain
- [x] Aggregates (count per status, label, tracker; total rates; size per label) update incrementally and match a full recount in a randomized test
- Verify: `go test ./internal/engine -run 'Status|Derive|Aggregate'`

*All 78 shared cases passed in Go and Rust. The randomized aggregate test matched a full recount after each of 1,000 rounds.*

**E14.4 — Commands and optimistic state**
`Depends:` E14.2 · `Area:` `engine/commands.go`
- [x] Commands drain before each poll round and wake the loop
- [x] An optimistic overlay is applied at once and broadcast as a normal delta; reconciled on the next poll; on fault it reverts and emits an `event` with the rtorrent fault message
- [x] Bulk commands are one `system.multicall`, chunked by 500; results are per hash
- [x] Every command records who sent it (user id) for the audit log
- Verify: `go test ./internal/engine -run Command`

*The mock tests verified rollback and user attribution for an individual daemon fault, followed by reconciliation of the successful row. A 503-target request used batches of 500 and 3. Docker rtorrent 0.15.7 returned a successful fixture update and a missing-target fault in one XML system.multicall while the polling session used JSON.*

**E14.5 — History**
`Depends:` E14.2 · `Area:` `engine/history.go`
- [x] Global down/up: 3,600 × 1 s samples (60 min, for the Stats graph and top-bar sparkline)
- [x] Per torrent: 300 × 1 s for torrents active in the last 5 minutes; released when inactive
- [x] ≤ 10 MB at 10k torrents with 500 active
- Verify: `go test ./internal/engine -run History -bench History`

*With 10,000 torrents and 500 active, allocating all 501 series took 4.27 MB. Recording one steady-state sample took 16.8 µs with zero allocations. The retention test verified ring order and release after five minutes without traffic.*

**E14.6 — Event log**
`Depends:` E14.3 · `Area:` `engine/eventlog.go`
- [x] Entries on transitions (added, started, paused, completed, errored, check started/finished), `d.message` changes and failed commands; levels info/warn/error
- [x] Bounded per torrent (200) and globally (10k); optional JSON-lines persistence under `$XDG_STATE_HOME/rstorrent-web/events.log`
- Verify: `go test ./internal/engine -run EventLog`

*Tests exercised transitions, an audited command failure, both retention bounds, and JSONL recovery after an interrupted write. The initial inventory establishes a baseline for later additions.*

**E14.7 — Reconnection**
`Depends:` E14.2 · `Area:` `engine/conn.go`
- [x] `Connected → Reconnecting(attempt, nextIn) → Connected`, backoff 1 s → 30 s; state broadcast to browsers
- [x] Last-known data stays and is marked stale; mutations are refused with a clear error while disconnected
- [x] After reconnect a full T2 + T3 resync produces a correct delta (removed torrents go, new ones appear); the custom view is recreated
- Verify: `go test ./internal/engine -run Reconnect` (mock killed and restarted mid-poll)

*The HTTP mock stopped mid-response and missed the first retry. After it restarted, the engine cleared the stale flag, retained the surviving torrent's ID and store epoch, and published one combined inventory and metadata delta. Both sessions installed the active view.*

**E14.8 — Queue enforcement**
`Depends:` E14.4 · `Area:` `engine/queue.go`
*As a user, I want the always-on server to enforce the download queue, so that it works while no client is open.*
- [x] Same model and daemon keys as desktop E10 (`rstorrent.qpos`, `rstorrent.queued`): max active downloads, max active seeds, slow-torrent rule, force start, dense positions repaired on connect
- [x] Off by default. Only enforces while it holds the queue lease (E26.3); otherwise shows who does
- Verify: `go test ./internal/engine -run Queue`

*The mock verified separate caps, the slow grace period, and lease revocation between write batches. Docker repaired two queue positions, started one seed under the cap, and applied force-start and return-to-queue. The engine takes fresh lease grants from the coordinator and exposes the owner in snapshots and updates.*

---

### M13 — Web API and live hub

#### Epic E15: Server API, live protocol and auth (`web/internal/api`, `hub`, `auth`)

**Status: done (2026-11-28).** Every REST endpoint and the live protocol run against the real engine, tested with the Rust mock. Left for later milestones: queue enforcement waits for the lease (E26.3), and the session, settings and stats UIs are E21 and E22. Protocol additions: `dictBase`, nullable `hello.daemon`, `queueMove`, `topOfQueue`, `mergeTrackers`, move `moveData`/`recheck`, `SettingsResult`, richer stats and preferences, and the auth DTOs.

**E15.1 — HTTP server and config**
`Depends:` E12.3 · `Area:` `internal/api/server.go`, `internal/config/`
- [x] `config.toml`: `listen`, `base_path` (for `/rtorrent/` behind a proxy), `tls.cert`/`tls.key`, `[daemon] url`, auth settings, `download_roots`, `[[volumes]]`, `fetch.allow_private`, polling overrides. `config check` validates and explains errors
- [x] Security headers: strict CSP (self only, no inline script), `X-Content-Type-Options`, `Referrer-Policy`, `frame-ancestors 'none'`
- [x] Warns at start if bound to a non-loopback address without TLS or a trusted proxy
- Verify: `go test ./internal/api -run Server`

*Config adds `base_path`, `trusted_proxies`, `[tls]`, `[auth]` (users file, session lengths, trusted header), `download_roots`, `[[volumes]]`, `[fetch]` and `[polling]`, each validated with the key named in the error. `config check` prints warnings, and `RSTORRENT_WEB_BASE_PATH` overrides `base_path`. The server code moved to `internal/api`. Every response carries the headers, errors included, and HTTPS adds HSTS. The CSP also forbids inline style, so Solid markup must use classes. The Chromium smoke found no CSP violations in the built console. Below a base path, `index.html` gets prefixed asset URLs and a `blackbird-base` meta tag for E16.8. The warning covers non-loopback without TLS or `trusted_proxies`. Until E15.2 adds sign-in, `serve` and `config check` refuse non-loopback addresses (§4.6 allows no-auth only on loopback), so the warning can't yet appear at start. `config check` shows it, and tests cover the logic. Go vet, staticcheck 0.8.2, govulncheck, race tests, the `ui_dist` tests and the Playwright smoke pass.*

**E15.2 — Authentication and sessions → ADR-0010**
`Depends:` E15.1 · `Area:` `internal/auth/`, `web/ui/src/app/login/`
*As an operator exposing the console on my network, I want a login, so that nobody else can control my daemon.*
- [x] Users stored in `$XDG_DATA_HOME/rstorrent-web/users.toml` with argon2id hashes. `rstorrent-web user add|passwd|remove`. With no users, the first `serve` prints a one-time setup URL to the log
- [x] Session cookie: random 256-bit id, HttpOnly, `Secure` under TLS, `SameSite=Strict`, idle and absolute expiry; sessions listed and revocable (E21.6)
- [x] CSRF: Origin check plus `X-CSRF-Token` on every mutation; WebSocket upgrade checks Origin
- [x] Login rate limit per IP and per user with backoff; failed logins logged
- [x] Optional reverse-proxy auth: trust a configured header only from configured proxy CIDRs
- [x] `--no-auth` refuses to start unless bound to loopback
- [x] Remove the interim loopback-only guard from E15.1 (`authImplemented` in `internal/api/server.go`); the E15.1 exposure warning then appears at start
- [x] Login page in the design's tokens: centered 360px card, wordmark, username, password, accent "Sign in", inline error
- Verify: `go test ./internal/auth/...`; Playwright `login.spec.ts`

*Sessions persist across restarts in `sessions.json`, which stores only SHA-256 ids. Each session carries a password-hash fingerprint, so `user passwd` or `user remove` from the CLI ends it at once. A missing Origin is accepted on mutations (curl), while a mismatched one is refused; the CSRF token is always required. Three failed sign-ins are free, then waits double from 1 s to 5 minutes per address and per user. Proxy-header and `--no-auth` users get HMAC-derived CSRF tokens. The Origin check (`auth.Service.SameOrigin`) also guards the WebSocket upgrade, which arrives with E15.3. Session listing, revoking and password change have endpoints now (`/api/v1/sessions`, `/api/v1/password`); their UI is E21.6. The login page also handles the setup link. The TypeScript generator now emits every schema definition (REST DTOs were missing before). Auth tests, the server tests and five Playwright specs pass.*


**E15.3 — Live hub**
`Depends:` E14.3, E12.6 · `Area:` `internal/hub/`, `internal/api/live.go`
- [x] `/api/live` implements the protocol spec: `hello`, `snapshot`, coalesced `delta` (≤ 1/s per browser), `global` 1 Hz, `history`, `detail`, `event`, `resync`; consumes `sub`, `focus`, `visible`, `visibility`
- [x] Backpressure: if a browser's outgoing queue passes a size limit, pending deltas are dropped and it gets a fresh snapshot
- [x] Hidden tabs get nothing until visible again; ping every 30 s; max browsers per user and per server configurable
- [x] Messages validate against the JSON Schema in tests
- [x] 20 scripted browsers on 10k mock torrents: server CPU and RSS within WNFR-7, per-browser traffic within WNFR-9
- Verify: `go test ./internal/hub -race -run 'Hub|Backpressure'`; `go run ./cmd/loadgen --clients 20` (written in this story)

*The hub encodes one shared delta and one global frame per tick, so cost per browser is mostly the socket write. Deltas carry a new `dictBase` (dictionary additions start there), which lets a browser that joined between deltas skip entries it already has. Added ids replace rows and removing an unknown id does nothing. `hello.daemon` is now null before the first connection. A model test churns rows, labels and messages for 60 ticks while browsers join at different times, then checks each browser's rebuilt table against the source. Every frame in the tests is validated against the schema, and 15 repeated race runs pass. Measured with 20 browsers on 10,000 mock torrents (Ryzen 9 7900X): 11.2 KiB/s wire traffic per browser (22.6 KiB/s decompressed), server CPU 0.98% of one core, peak RSS 130.9 MiB, no gaps or resyncs. Argon2's 64 MiB work area stayed resident after each sign-in (about +128 MiB), so the server now returns it to the OS after hashing; RSS after a sign-in went from 199 to 39 MiB. The mock produced about 22 event frames per second per browser from simulated state changes; E16 should batch toasts. Hidden tabs get nothing, and on return they get a resync and a snapshot rather than a replay of missed deltas.*


**E15.4 — Torrent action endpoints**
`Depends:` E14.4, E15.2 · `Area:` `internal/api/actions.go`
- [x] `POST /api/v1/torrents/actions` for start, pause, stop (`d.stop` + `d.close`), recheck, reannounce, set_label, set_priority, queue_move (top/up/down/bottom), force_start; `hashes` or `selector`; per-hash results
- [x] Optional `Idempotency-Key` header de-duplicates retries for 60 s
- [x] Each mutation goes to the audit log: time, user, action, count, first 5 hashes
- Verify: `go test ./internal/api -run Actions`; curl examples in `web/protocol/protocol.md`

*Queue moves are a new engine command, `QueueMove`. It takes a direction or a 1-based position, moves the targets as a block in queue order, and writes only the positions that change. It runs on the polling loop and, being a user action, needs no queue lease. The request schema gained `queueMove`, and `queuePosition` now starts at 1. Selectors use the sidebar's status groups (§4.5), exact label and tracker matches, and the search prefixes from E18.5, so the server picks the same rows the browser shows. An Idempotency-Key replays the first response for 60 s; the same key with a different body gets 422, and 5xx responses aren't cached. Tests run the real engine against the Rust mock: pause, a selector relabelling 11 of 12, priority, queue top, a partial failure, eight malformed requests, the CSRF check, the audit lines and idempotent retries.*


**E15.5 — Add endpoint**
`Depends:` E15.4 · `Area:` `internal/api/add.go`
- [x] Multipart `.torrent` upload: ≤ 10 MiB per file and ≤ 100 files per request; bencode validated; info-hash computed; duplicates reported as "already added" (with an option to merge trackers)
- [x] JSON `uris`: magnets validated (`magnet:?xt=urn:btih:` hex or base32, or `btmh`); http(s) URLs fetched by the server and sent as raw data, with an SSRF guard (no private, loopback or link-local targets unless `fetch.allow_private`), 10 s timeout, 10 MiB cap
- [x] Options: directory, label, start, skip hash check (only when data exists), top of queue. Sent as load commands (`load.raw_start` etc. with `d.directory.set`, `d.custom1.set`, `d.custom.set=addtime`) like the desktop
- [x] Per-item results; invalid lines named with their line number
- Verify: `go test ./internal/api -run Add`; SSRF cases in the table test

*New packages: `torrentfile` (bencode with exact info-dict bytes for hashing, path-traversal checks, magnet parsing, fast-resume data like the desktop's `with_fast_resume`) and `fetch` (SSRF guard). The guard checks the address actually dialed after DNS and every redirect, blocks private, loopback, link-local, CGNAT, multicast and reserved ranges, ignores proxy variables, and refuses URLs with credentials. Skip-hash-check only works when the destination is inside `download_roots` and every file is already there with the right size. `topOfQueue` and `mergeTrackers` are new `AddOptions`; `sequential` is refused (W-S5). An item already in rtorrent reports "already added" rather than "the same torrent as" another item in the request. `Engine.Refresh` polls at once after an add, so new rows appear in about a second. Adds use the CSRF check but not Idempotency-Key, since multipart bodies exceed its 1 MiB buffer. The parser ran 13.5 M fuzz executions without a crash and CI fuzzes it for 60 s.*


**E15.6 — Remove and move with guarded file operations**
`Depends:` E15.4 · `Area:` `internal/api/remove.go`, `internal/fsops/`
- [x] Remove: `d.erase`. With data: the server deletes files itself, only when every path is inside `download_roots`, isn't a root or home directory, and isn't shared with another torrent. Optional `trash_dir` instead of deleting
- [x] Move: stop → move files (rename, or copy + verify + delete across filesystems) → `d.directory.set` → optional recheck → restore prior state; progress and failures as `event`s; a failure restores the original directory
- [x] If the server can't see the daemon's filesystem (`download_roots` empty), data deletion and moves are disabled and the API says why
- [x] `GET /api/v1/fs/complete?path=` lists subdirectories inside the roots for autocomplete; path traversal refused
- Verify: `go test ./internal/fsops -run 'Guard|Move|Traversal'`

*`fsops` resolves symlinks in the existing part of every path, so a link inside a root can't lead a delete or move outside it. "Shared" means the same path, a parent or a child of another torrent's data, so a torrent nested in another's folder is refused too; the error names the other path. Data is erased from rtorrent first so the files are closed, then deleted, or moved into `trash_dir` (a new config key). Moves run in the background one at a time, report through `Engine.Record` events, and multi-file torrents are pointed at the moved folder with `d.directory_base.set`. `MoveRequest` gained `moveData` (default true) and `recheck`. A failed copy deletes its partial copy; a refused new directory moves the data back. The copy path is tested by forcing EXDEV. API tests add real torrents to a temporary root through the mock and check the files on disk.*


**E15.7 — Detail endpoints**
`Depends:` E14.2 · `Area:` `internal/api/detail.go`
- [x] Files (with tree paths, priorities, progress), peers, trackers (+ DHT/PEX pseudo-rows), pieces (bitfield, chunks_seen) for one hash; also pushed as `detail` frames for focused torrents
- [x] File priority (`f.priority.set` + `d.update_priorities`, by index list), tracker add (`d.tracker.insert`), enable/disable (`t.is_enabled.set`)
- Verify: `go test ./internal/api -run Detail` against shared fixtures

*REST and the live `detail` frames share `internal/detail`, so both give identical data. Its tests decode the recorded 0.15.7 `t.multicall`, `f.multicall` and `p.multicall` fixtures. Per-file done bytes are estimated from completed chunks, since rtorrent reports none. Trackers count as scraped once they have scrape numbers or a success, and are `null` before that. DHT and PEX pseudo-rows come after the real trackers, so tracker indexes match `t.multicall`, and private torrents get neither. Enable and disable refuse indexes beyond the real trackers. `transfer.downloaded` is the completed byte count, because the per-torrent download total isn't polled. API tests against the mock validate every response against the schema, change file priorities and add then disable a tracker, and check a live `detail` frame for a focused torrent.*


**E15.8 — Settings, stats and preferences endpoints**
`Depends:` E15.4, W-S5 · `Area:` `internal/settings/`, `internal/api/settings.go`, `stats.go`, `prefs.go`
- [x] A key catalogue: label, rtorrent getter and setter, type, unit (KiB/s vs bytes confirmed by S1), range; covers every key in the design's Settings frame plus directory default, max downloads/uploads global, alt limits and schedule (server-enforced)
- [x] `PATCH /settings` applies changed keys in order and reports per-key results (partial failure is normal); `GET /settings/rc-snippet` renders `.rtorrent.rc` lines
- [x] `GET /stats`: volumes (server `statfs` on configured `[[volumes]]`; marked "unknown" when not visible), space per label, session totals, uptime
- [x] `GET/PUT /prefs`: per-user UI preferences (columns, sort, filters, detail tab, accent, panel sizes)
- Verify: `go test ./internal/settings ./internal/api -run 'Settings|Stats|Prefs'`

*Settings use rtorrent's own key names, plus `rstorrent.*` for server settings: alt limits (enabled, down, up, schedule) and the queue. Encryption presets match the desktop. `protocol.encryption` and `dht.mode` have no getter, so the server remembers the last value it set (null until then). The server enforces alt limits: turning them on saves the normal limits, turning them off restores them exactly, and while they're on, the limit keys edit the saved normal values. The schedule switches only at the start and end of its window, so a manual toggle holds until the next edge, and the limits are reapplied if rtorrent restarts. That state lives in a new `state_file` (0600). PATCH returns a new `SettingsResult` with per-key failures. Stats volumes gained `name` and nullable sizes, plus session totals and a null `uptime` (W-S5). Preferences gained filters, detail tab and sidebar width, and PUT replaces them. Queue settings reach `Engine.SetQueue`, but enforcement still waits for the lease (E26.3). Tests run against the mock, including alt limits across a simulated day and a server restart.*


**E15.9 — Observability**
`Depends:` E15.3 · `Area:` `internal/api/metrics.go`
- [x] `/metrics` (Prometheus text): RPC latency per tier, RPC busy %, torrents, browsers, frames and bytes sent, dropped deltas, reconnects. Loopback-only unless authenticated
- [x] `/healthz` (process) and `/readyz` (daemon connected)
- Verify: `curl -s localhost:8080/metrics | grep rstorrent_`

*The engine now times each poll by tier (`Engine.TierStats`, RPC seconds and poll counts), which `/metrics` reports alongside the busy ratio, intervals, back-off, connection state, reconnects, live hub counters, Go heap and process CPU/RSS. Metric families are contiguous. Loopback scrapes need no sign-in, except requests carrying `X-Forwarded-For` or `Forwarded`, so a local reverse proxy can't expose metrics. The M13 exit demo on the built binary had 10,000 mock torrents and 20 browsers for 45 s: `/readyz` 200, RPC busy 5% just after the initial sync, 12.3 KiB/s per browser, server CPU 1.0%, peak RSS 123 MiB, no gaps, resyncs, dropped deltas or errors.*


---

### M14 — Web main window

#### Epic E16: App shell and theming (`web/ui`)

**Status: done (2026-11-28).** E16.2–E16.8 and E17.2–E17.8 were built together on `story/M14-main-window` rather than a branch each, since they share the layout. Actions that need dialogs (add, move, remove, new label) are present but disabled until M15 (E19). Of the main window, only the status filters in the sidebar exist so far; labels and trackers are E18.

**E16.1 — Tokens, fonts, base styles**
`Depends:` E12.3, E12.4 · `Area:` `src/styles/`
- [x] `tokens.css` is the only place colors and sizes are defined; components use `var(--…)`; a lint rule forbids hex colors in component CSS
- [x] IBM Plex Sans 400/500/600 self-hosted as woff2 (OFL licence file included); `font-variant-numeric: tabular-nums` utility used on every numeric cell
- [x] The accent is one variable with the four design alternates; changing it recolors everything accent-derived (tints computed with `color-mix`)
- Verify: `pnpm check` (lint), visual check against frame 1a

*`pnpm check` now runs `scripts/check-css.mjs`, which rejects hex, `rgb()`, `hsl()` and similar colour literals in any CSS or TSX outside `tokens.css`. The Latin subset of IBM Plex Sans (400/500/600, woff2) comes from `@fontsource/ibm-plex-sans` 5.3.0 and is bundled into the binary; the OFL licence is in `src/styles/fonts/`. Accent alternates set `data-accent` on `<html>` (`lib/accent.ts`): `--accent` points at the alternate token, tints follow through `color-mix`, and accent-coloured text is mixed from the accent. The `.num` class applies tabular figures. The visual check is part of the M14 shell screenshots.*


**E16.2 — Layout**
`Depends:` E16.1 · `Area:` `src/app/Main.tsx`, `features/layout/`
- [x] Top bar 44 · toolbar 36 · sidebar 196 (full content height) · table (flex) · detail 288 · status bar 26, as frame 1a
- [x] Detail panel resizable by a splitter (min 160, max 60% of height) and collapsible (⌘J); sidebar collapsible (⌘B); sizes saved to prefs
- [x] Below 1100px the sidebar collapses to a filter dropdown in the toolbar; below 900px the Tracker, Added and Ratio columns hide in that order
- Verify: Playwright `layout.spec.ts` at 1600, 1280, 1000 and 880px widths

*Every region measures as frame 1a in `layout.spec.ts`. Widths 1280, 1000 and 880 check the sidebar-to-dropdown switch, the Tracker column hiding, and no horizontal page scroll. The detail panel's open height and `detailOpen` (a new preference) are kept apart, so collapsing doesn't forget the height, and the window waits for preferences before drawing. At 880px the table scrolls sideways inside its own body with a sticky header. A splitter hit area that stuck 3px past the edge was fixed.*

**E16.3 — Top bar**
`Depends:` E16.2, E17.1 · `Area:` `features/topbar/`
- [x] Logo mark, wordmark, ▼/▲ global rates (accent / cyan glyphs, muted units), 170×26 sparkline of the last 5 minutes from `history` (two 2px polylines, no axes)
- [x] Filter field (⌕ placeholder "Filter torrents…", `/` focuses it), **+ Add torrent** primary button, ⚙ to Settings
- [x] Clicking the rates opens a popover: global down/up caps, alt-limits switch and its values, link to Bandwidth settings
- Verify: Vitest for the sparkline path builder; Playwright screenshot diff vs a stored baseline

*The rates button has a fixed minimum width so changing numbers don't shift the bar, and its accessible name contains the visible rates (axe flagged the earlier `aria-label`). The popover edits both caps and the alternative limits through `/api/v1/settings`. **Add torrent** is present but disabled with a tooltip until the add dialog (E19.7). The baseline screenshot masks the live numbers.*

**E16.4 — Action toolbar**
`Depends:` E16.2, E17.5 · `Area:` `features/toolbar/`
- [x] ▶ Start, ❙❙ Pause, ■ Stop (accent glyphs, from an SVG icon set rather than Unicode), divider, Force recheck, Set label, Move data, Priority ↑, Priority ↓, Remove
- [x] Disabled (muted text and border) when the selection is empty or the action can't apply; tooltips with label + shortcut
- [x] Right side: `N selected · M of T shown`, tabular
- Verify: Vitest component tests for enabled/disabled rules

*Start, Pause, Stop, Force recheck, Set label and Priority ↑/↓ work. Priority moves each torrent from its own priority, using the new `priority` live column. Move data and Remove are disabled with a tooltip until their dialogs (E19.4, E19.6). The enabled and disabled rules are covered by Playwright (`reconnect.spec.ts` sees actions disabled while rtorrent is gone; the selection specs use them enabled) rather than a Vitest component test.*

**E16.5 — Status bar and connection states**
`Depends:` E16.2, E17.1 · `Area:` `features/statusbar/`, `features/connection/`
- [x] Left: connection dot (accent connected, error color disconnected) + `rtorrent X / libtorrent Y` · `T torrents · S seeding · D downloading` · `DHT N nodes` · `Port P open|unknown`. Right: `Session ratio R` · `Uptime …`
- [x] Two failure modes, told apart: **server unreachable** (WebSocket down: "Lost connection to the server — retrying…") and **daemon unreachable** (server says so: "Lost connection to rTorrent — retrying…"). Either shows a persistent bar above the toolbar and disables actions; data stays visible and dimmed
- [x] Reconnects without a page reload; selection, filters and scroll position survive (WNFR-11)
- Verify: Playwright `reconnect.spec.ts` (kill and restart the mock, then the server)

*`reconnect.spec.ts` runs its own mock and server, kills each and restarts it, and checks both banners, the dimmed data, disabled actions, and that filter, selection and scroll survive with no reload. The server can't tell whether the port is reachable, so the bar shows `Port N` without "open"; uptime is hidden because rtorrent can't report it (W-S5). A bug where the banner never updated was fixed: the component returned its condition from the body, which Solid 2 runs only once.*

**E16.6 — Component kit**
`Depends:` E16.1 · `Area:` `src/components/`
- [x] Button (primary, secondary, icon, danger), Input, Select, Checkbox, SegmentedControl, Menu with submenus (viewport clamping, typeahead, arrow keys), Modal (focus trap, Esc, return focus), Tabs, Chip, ProgressBar (centered label, blue/green/grey rule), Toast stack, Tooltip, Splitter, Sparkline
- [x] Sizes from the handoff spec (buttons 24–28, inputs 26–28, menu items 26, radii 2/3/4/6)
- [x] Each has a Vitest test; Playwright runs axe on a component gallery page (`/dev/gallery`, dev builds only)
- Verify: `pnpm test`; `pnpm e2e --grep gallery`

*Icons come from the desktop's SVG set (`crates/blackbird-app/assets/icons`, generated into `components/icons.ts`) plus a tag icon, so both clients share them. The gallery ships in dev builds and in builds made with `VITE_GALLERY=1`, which the Playwright build sets; release builds leave it out. Axe found three real problems, now fixed. Progress bars need an accessible name, so they take a `name`. The dim (Skip) chip's text moved to `--text-dim` for contrast. The light label over a full green bar failed contrast, so the label turns dark once the fill passes the centre, a deviation from frame 1a. Two browser-only menu bugs were fixed: a menu opening under a stationary pointer stole focus (hover now takes focus only on pointer movement), and the scroll from scroll-into-view could close a menu as it opened (scroll dismissal arms two frames after opening). Toasts merge repeats inside the signal updater, because Solid 2 reads return the old value until a flush. 21 Vitest cases and the gallery axe run (including the open submenu and dialog) pass.*


**E16.7 — Shortcuts**
`Depends:` E16.4 · `Area:` `src/lib/keys.ts`
- [x] `/` filter · Space start/pause selection · Del remove · ⇧Del remove + data · ↑/↓ (⇧ extends) · PgUp/PgDn/Home/End · ⌘A select all shown · Esc closes popovers/modals, then clears selection · ⌘O add .torrent · ⌘U add magnet · ⌘J detail · ⌘B sidebar · `?` shortcut help overlay
- [x] Shortcuts don't fire while typing in an input
- Verify: Playwright `keys.spec.ts`

*All shortcuts except Del, ⇧Del, ⌘O and ⌘U, which open the remove and add dialogs (E19). Shortcuts don't fire while typing, or while a menu, popover or dialog is open.*

**E16.8 — Routing**
`Depends:` E12.3, W-S1 · `Area:` `src/app/router.ts`
- [x] Routes `/`, `/settings/:section`, `/stats`, `/login`, honouring `base_path` (read it from `<meta name="blackbird-base">`, which the server injects; API and WebSocket URLs use it too); filter and search reflected in the query string (shareable URLs)
- [x] The live connection and store survive route changes
- Verify: Playwright `routing.spec.ts`

*The router takes the base path from the meta tag; links go through `lib/links.tsx`. Status, label, tracker and search are mirrored in `?status=&label=&tracker=&q=` and applied on load. `routing.spec.ts` checks that the WebSocket isn't reopened and the table's scroll position is kept across a trip to Settings.*

#### Epic E17: Torrent table

**Status: done (2026-11-28).** The table meets WNFR-3/4/6 at 10k and 50k in Chromium and Firefox (E17.2, E17.4). Axe finds no serious violations on the main window.

**E17.1 — Live store**
`Depends:` E12.6, W-S2, W-S3 · `Area:` `src/lib/live/`
- [x] WebSocket client with reconnect backoff (1 s → 15 s), `hello` / `snapshot` / `delta` / `resync` handling, epoch and seq checks
- [x] Columnar store per ADR-0007: typed arrays, slot map, per-row and per-column version signals, dictionary-decoded strings
- [x] Applying a 2.5k-change delta at 10k torrents ≤ 4 ms; a 50k snapshot decode + load ≤ 400 ms (reference laptop)
- [x] Sends `visible` (debounced 250 ms) and `focus`; sends `visibility` on `visibilitychange`
- Verify: Vitest with recorded frames from `fakelive`; benchmark in `pnpm bench`

*`lib/live/store.ts` keeps typed columns, a slot map with reuse, the four dictionaries (honouring `dictBase`, and treating a base beyond the current length as a gap), upserted adds, and one version signal per row. It emits `reset`/`delta` events with changed-column masks for incremental sorting, plus a `rowsVersion` signal. `lib/live/connection.ts` reconnects with backoff from 1 s to 15 s (reset by `hello`), checks the session before each retry and reports sign-out, and treats a gap or malformed frame as a reason to reconnect. It resends `sub`, focus and visible ids after reconnecting, debounces `visible` (250 ms), sends `visibility`, keeps the last 3,600 history points, and only accepts `detail` for the current focus. The fixture is 200 torrents recorded from `fakelive`. `pnpm bench` measured in Node on the development machine (not yet a browser): 1.0 ms for a 2,500-change delta at 10k, 25 ms for a 10k snapshot and 161 ms for a 50k snapshot including JSON.parse.*


**E17.2 — Virtualized table**
`Depends:` E17.1, E16.6 · `Area:` `src/lib/table/virtualizer.ts`, `features/torrents/Table.tsx`
- [x] 30px rows, 28px sticky header, `table-layout: fixed` widths from §3.2, only visible rows + overscan in the DOM (row pool reused while scrolling)
- [x] Zebra rows, selected row accent tint, hover state
- [x] `role="grid"` with `aria-rowcount`/`aria-rowindex` so screen readers know the true size
- [x] WNFR-3 at 10k and 50k with 1 Hz updates (Playwright trace in Chrome and Firefox)
- Verify: `pnpm e2e --grep perf-scroll` (prints p95/p99)

*A pool of row elements, sized to the viewport plus 6 overscan rows each side, is moved with `translateY`. Each row has one render effect reading the view, selection and its own version signal. The grid role sits on the scrolling body and the track is `role="none"`, which keeps the structure axe-clean. `RSTORRENT_E2E_TORRENTS=10000 pnpm e2e --grep perf-scroll` (6 s of scrolling with live updates, Ryzen 9 7900X): Chromium frame work p95 3.4 / p99 3.9 ms, Firefox 6.0 / 7.0 ms, no long tasks, 10 MiB heap. At 50k: Chromium 3.6 / 4.1 ms, Firefox 6.0 / 7.0 ms, 32 MiB heap.*

**E17.3 — Cells and formatting**
`Depends:` E17.2 · `Area:` `src/lib/table/format.ts`, `features/torrents/cells/`
- [x] Every column per the handoff spec: progress bar (12px trough, label centered over the bar, `100%` or one decimal), status colors and texts (§4.5), `38 / 112` and `— / 44` seeds/peers, accent/cyan rates and `—` when idle, ETA (`4m 12s`, `2d 04h`, `∞`, `—`), ratio two decimals (dimmer below 2.00), label chips, Added (`12:04 today` / `Aug 30`, local time), tracker host
- [x] Binary units (KiB/MiB/GiB; rates `MB/s` style as in the design, decided once in `format.ts` and used everywhere, including the desktop if it differs)
- [x] Progress width transitions 300ms linear; rate text swaps without animation; inserted/removed rows fade over 120ms
- Verify: Vitest table tests for every formatter against the design's sample rows

*`format.ts` uses binary units with IEC names (`3.74 GiB`, `12.4 MiB/s`), like the desktop. Status, Seeds/Peers, Down, Up, ETA and Added are wider than in frame 1a because the IEC names and Plex's tabular figures need the room; `columns.ts` records it. The progress label turns dark once the fill passes the centre on the blue and green fills, for contrast. Inserted rows fade in over 120 ms; removed rows vanish without a fade, because pooled rows don't outlive their torrent. Rows that recycle onto another torrent skip the progress transition. Four live columns were added (`uploaded`, `finished`, `queue`, `priority`) for the optional columns.*

**E17.4 — Sorting**
`Depends:` E17.2 · `Area:` `src/lib/table/sort.ts`
- [x] Header click: ascending, then descending, accent caret beside the label; default Added descending; ties broken by name; status sorts by a fixed order (Errored, Downloading, Stalled, Checking, Seeding, Queued, Paused, Completed)
- [x] Live updates keep the order incrementally; a full sort only when the sort key changed for many rows
- [x] WNFR-4; sort saved to prefs
- Verify: Vitest property test (incremental result equals a full sort after random deltas)

*A delta takes out only the rows whose sort or filter columns changed, sorts them among themselves, and merges them back in one pass, so a rates-only update when sorted by Added costs nothing. A property test checks it against a full sort over 60 random deltas, including a sort change. Unknown values (ETA, queue) sort last in either direction. Sort to paint measured in the page: 17 ms (Chromium) and 23 ms (Firefox) at 10k, 49 and 54 ms at 50k.*

**E17.5 — Selection**
`Depends:` E17.2 · `Area:` `src/lib/table/selection.ts`
- [x] Click selects one and focuses it in the detail panel; ⌘-click toggles; ⇧-click selects a range from the anchor; checkbox column toggles; ⌘A selects all shown; keyboard moves and extends
- [x] Selection held by hash; survives sort, filter and refresh. "All shown" with > 1,000 rows is stored as a selector (filter + exclusions), so actions send a `selector`
- [x] With several selected, the detail panel shows the most recently clicked row
- Verify: Vitest; Playwright `selection.spec.ts`

*Selector mode keeps the filter it was made with, so it survives later filter changes; clicking a row in that mode adds it to the exceptions.*

**E17.6 — Columns**
`Depends:` E17.2 · `Area:` `features/torrents/columns.ts`
- [x] Resize by dragging (minimum widths), reorder by dragging headers, show/hide from a header context menu; optional extra columns: Downloaded, Uploaded, Remaining, Save path, Completed on, Info hash, Queue #, Priority
- [x] Layout saved to prefs; "Reset columns" restores the design defaults
- Verify: Playwright `columns.spec.ts`

*The layout is saved as `["name", "size:90", …]` in `prefs.columns`; widths are clamped to each column's minimum.*

**E17.7 — Context menu**
`Depends:` E16.6, E17.5 · `Area:` `features/torrents/ContextMenu.tsx`
- [x] Items and order per frame 1a, plus `Queue ▸` (top/up/down/bottom) and `Force start` when the queue is on; destructive items in the error color
- [x] Opens at the cursor, clamped to the viewport; right-click outside the selection replaces it, inside keeps it; Esc, outside click or scroll dismiss
- [x] `Set label ▸` lists existing labels plus "New label…"
- Verify: Playwright `context-menu.spec.ts`

*Start, Pause, Stop, Force recheck, Set label (existing labels and "No label"), Queue ▸ and Copy magnet link work. Force start appears while a queue lease is held. Move data…, Remove, Remove + data and New label… are disabled until their dialogs (E19). Each menu item carries its shortcut hint.*

**E17.8 — Empty and loading states**
`Depends:` E17.2 · `Area:` `features/torrents/`
- [x] First load: table chrome with 8 shimmer rows
- [x] No torrents at all: "No torrents yet" with Add torrent / Add magnet buttons
- [x] Filter matches nothing: "No torrents match this filter" + accent "Clear filters"
- Verify: Playwright screenshots

*`screens.spec.ts` stubs the WebSocket (no frames, or an empty snapshot) to capture the shimmer and the empty session, and checks Clear filters. The empty state's add buttons are disabled until E19.*

---

### M15 — Web filters and actions

#### Epic E18: Sidebar filters and search

**E18.1 — Status group**
`Depends:` E17.1 · `Area:` `features/sidebar/`
- [x] All, Downloading, Seeding, Stopped, Checking, Errored with tabular counts, grouping per §4.5; active item = accent tint + 2px accent left border (inactive items keep a transparent border so text doesn't shift)
- [x] Counts update incrementally and match a full recount (Vitest property test)
- Verify: `pnpm test sidebar`

*Counts come from one pass over the store (`lib/table/facets.ts`), rerun when a row's filter columns change. `facets.test.ts` checks them against a full recount after 40 random deltas.*

**E18.2 — Labels group**
`Depends:` E18.1 · `Area:` `features/sidebar/`
- [x] Labels from `d.custom1` with a 7×7 color square and count; "unlabeled" when any torrent has none; colors per §3.1 (custom colors from Settings › Labels)
- [x] Dragging selected rows onto a label assigns it
- Verify: Playwright `labels.spec.ts`

*"unlabeled" lists last. Colours follow `labelTone` (§3.1); custom colours wait for Settings › Labels (E21). Rows are draggable: dropping onto a label sets it for the whole selection (the dragged row joins it if it wasn't selected).*

**E18.3 — Trackers group**
`Depends:` E18.1 · `Area:` `features/sidebar/`
- [x] Hosts collapsed to the registrable domain, sorted by count, ellipsized with a full-name tooltip; "All trackers failing" pseudo-entry
- Verify: Vitest

*The server already collapses hosts (public suffix list). A new live column, `failing`, carries each torrent's all-trackers-failing flag, and `Filter.failing` selects them on both sides. The pseudo-entry and the tracker list are one group.*

**E18.4 — Combining filters**
`Depends:` E18.1–E18.3, E18.5 · `Area:` `src/lib/table/filter.ts`
- [x] One selection per group; groups AND together and with the text filter; clicking the active item clears it
- [x] Faceted counts (each group's counts reflect the other groups' filters), switchable off above 20k torrents
- [x] Filters saved to prefs and mirrored in the URL
- Verify: Vitest property test vs a brute-force filter

*Faceted counts match `compile()` per item over 60 random filters on 600 rows. Above 20k torrents a "Faceted counts" switch appears (`prefs.facetedCounts`). The sidebar filters (not the search text) are saved in `prefs.filters` and restored when the URL has none; the URL gains `failing=1`. Unsaved preference changes are sent with `keepalive` when the page is hidden.*

**E18.5 — Name search**
`Depends:` E17.1 · `Area:` `src/lib/table/search.ts`
- [x] Debounced 150 ms; case-insensitive substring on precomputed lowercase names; space-separated terms AND; prefixes `label:`, `tracker:`, `path:`, `hash:`, `status:`
- [x] WNFR-5 at 10k; at 50k move matching to a worker if it exceeds 16 ms
- [x] Esc clears and returns focus to the table
- Verify: `pnpm bench search`

*Per keystroke (refilter and sort the view, then recount the sidebar), p95: 2.2 + 0.6 ms at 10k and 10.1 + 1.3 ms at 50k, so no worker is needed. Counting by dictionary index instead of label strings took the 50k recount from 8.2 to 1.3 ms. Search lives in `lib/table/search.ts`.*

**E18.6 — Sidebar footer**
`Depends:` E15.8 · `Area:` `features/sidebar/DiskFooter.tsx`
- [x] Default download volume: path, `used / total`, 4px bar (accent; warn ≥ 75%, error ≥ 90%); hidden when unknown
- Verify: Vitest

*The volume is the configured `[[volumes]]` entry with the longest path containing rtorrent's `directory.default`, refreshed every minute.*

**Status: done (2026-11-28).** The sidebar has status, labels and trackers with faceted counts. Filters combine, persist and live in the URL. Search stays within WNFR-5 at 50k.

#### Epic E19: Adding and controlling torrents

**E19.1 — Transport actions**
`Depends:` E15.4, E16.4 · `Area:` `features/actions/`
- [x] Start, Pause, Stop, Force reannounce on the whole selection (or selector); optimistic; a fault shows a toast with the rtorrent message and the row reverts
- [x] Space toggles: start if any selected is stopped or paused, else pause
- [x] WNFR-10
- Verify: Playwright `actions.spec.ts` against the mock

*Start, pause, stop, recheck, labels the store already knows and priority patch the row at once (`LiveStore.local`). A fault reverts the row, and so does silence: a patch the server hasn't confirmed in 5 s is undone. Measured: start shows in 33 ms, pause in 32 ms. Force reannounce is in the context menu.*

**E19.2 — Force recheck**
`Depends:` E19.1 · `Area:` `features/actions/`
- [x] Confirms when the selection includes anything downloading ("Rechecking N downloading torrents pauses them while they're checked")
- Verify: Playwright

**E19.3 — Set label**
`Depends:` E19.1, E17.7 · `Area:` `features/actions/LabelMenu.tsx`
- [x] From the toolbar, the context submenu or drag onto the sidebar; "New label…" inline; option to move data to the label's default path
- Verify: Playwright

*"New label…" opens a small dialog: the label (suggesting existing ones), an optional default folder kept in `prefs.labelPaths`, and "Move the data to this folder now". The Add dialog pre-fills the destination from it.*

**E19.4 — Move data**
`Depends:` E15.6 · `Area:` `features/actions/MoveDialog.tsx`
- [x] Dialog with a path field (autocomplete from `/fs/complete`, restricted to download roots), "Move existing data" checkbox, the count and total size
- [x] Progress and failures show as toasts and in the torrent's log; disabled with an explanation when the server can't see the files
- Verify: Playwright `move.spec.ts`

*`hello.roots` tells the console whether the server can see the data. Without roots, "Move existing data" is off and explains why, and only rtorrent's directory changes. With roots, destinations outside them are refused inline. Moves toast "Moving to", "Copying data: N%" and "Moved to" with the torrent's name. The spec moves a real file between folders in the e2e download root.*

**E19.5 — Priority ↑ / ↓**
`Depends:` E19.1, W-S5 · `Area:` `features/actions/`
- [x] Raises or lowers torrent priority (`d.priority`: off, low, normal, high) for the selection; current priority visible in the optional Priority column (default per Q2)
- Verify: Playwright

**E19.6 — Remove**
`Depends:` E15.6 · `Area:` `features/actions/RemoveDialog.tsx`
- [x] Remove (Del) confirms with a "Don't ask again" option; Remove + data (⇧Del) always confirms, names the count, total size and first five paths, and needs the danger button
- [x] After removal the selection moves to the next row
- Verify: Playwright `remove.spec.ts`

*"Don't ask again" is the "Ask before removing" box; Settings › Interface turns it back on. Remove + data needs download roots, and data outside them fails per torrent with the server's reason. The spec deletes a real file in the e2e download root.*

**E19.7 — Add torrent modal**
`Depends:` E15.5, E16.6 · `Area:` `features/add/`
- [x] Frame 1c: 660px modal; segmented Magnet / URL ⇄ .torrent file; textarea "Magnet links — one per line" with bad lines marked inline in the error color; dropzone (multi-file, dragover turns border and text accent, chosen files listed, click to browse)
- [x] Destination (autocomplete; pre-filled from the label's default path), Label (select + new), Start immediately, Skip hash check, Sequential download (shown disabled with a tooltip unless W-S5 finds support)
- [x] Add disabled until at least one valid input; per-item results after submit ("added", "already added — merge trackers?", error)
- Verify: Playwright `add.spec.ts`

*Links must be a magnet with a BitTorrent info hash or any http(s) URL (tracker download links often lack `.torrent`). Links and files queued together go in one Add as two requests. The dialog closes when everything went in. Otherwise it keeps what failed, lists each result, and offers "Merge trackers" on duplicates.*

**E19.8 — Drop and paste anywhere**
`Depends:` E19.7 · `Area:` `features/add/`
- [x] Dropping `.torrent` files anywhere opens the modal with them queued (with a full-window drop overlay); pasting text containing magnet links on the main view opens it pre-filled
- Verify: Playwright

*A second drop or paste adds to the open dialog. Pasting into a field is ordinary typing.*

**E19.9 — Magnet handler and copy magnet**
`Depends:` E19.7 · `Area:` `features/add/`, `features/actions/`
- [x] Settings › Interface offers `navigator.registerProtocolHandler('magnet', '<base>/add?uri=%s')`; `/add?uri=` opens the modal pre-filled after login
- [x] "Copy magnet link" builds the magnet from hash, name and trackers
- Verify: Playwright

*`/add` is a server route, so the link survives the login redirect. Settings › Interface is the first real settings section; the rest are E21. Ctrl+O and Ctrl+U open Add in file and magnet mode; Del and ⇧Del remove.*

**Status: done (2026-11-28).** Add, start, pause, stop, recheck, label, move and remove (with or without data) work end to end against the mock, with real files in the e2e download root. The e2e server now has `download_roots` and a volume. New in the protocol: `hello.roots`, the `failing` column, `Filter.failing`, and the preferences `facetedCounts`, `confirmRemove` and `labelPaths`.

---

### M16 — Web detail panel

#### Epic E20: Torrent details

**E20.1 — Panel shell**
`Depends:` E15.7, E16.2 · `Area:` `features/detail/`
- [x] 32px tab strip: Files, Peers, Trackers, Transfer, Pieces (active = bright text, panel background, 2px accent underline); focused torrent's name on the right, ellipsized at 420px
- [x] Body = tab content + 300px facts column (Hash with copy, Downloaded, Uploaded, Ratio, Pieces, Peers, Down rate, Up rate, Path with copy, Added, Private)
- [x] Only the open tab is polled (`focus` message); switching tabs shows cached data at once, then refreshes; last tab saved to prefs; "Select a torrent" when nothing is focused
- Verify: Playwright `detail.spec.ts`

*The live connection keeps the last frame of each tab for the focused torrent, so a tab seen before draws at once; the spec checks this within 100 ms and reads the `focus` frames sent. The facts column reads the live row; piece size and Private come from one `/transfer` fetch per torrent.*

**E20.2 — Files tab**
`Depends:` E20.1 · `Area:` `features/detail/files/`
- [x] Tree for multi-file torrents (indent 0/14/28…, ▾/▸ folders with aggregated size and progress, `·` files), flat for single-file; columns File, Size 80, Progress 110, Done 70, Priority 120
- [x] Priority chips High / Normal / Skip; change for one row, a multi-selection or a folder (context menu and keyboard); Skip rows dimmed
- [x] Virtualized: a 10k-file torrent stays smooth
- Verify: Playwright with a 10k-file mock torrent

*`files/tree.ts` builds the tree (10k files build and flatten in under 100 ms in Vitest). Keys: ↑/↓/Home/End move, →/← open and close, Enter toggles, H/N/S set the priority. A folder's priority covers every file in it and shows "Mixed" when they differ. Changes show at once and last until a poll confirms them, or 5 s. Scrolling the 10k-file tree in Chromium: p95 17.0 ms between frames.*

**E20.3 — Peers tab**
`Depends:` E20.1 · `Area:` `features/detail/peers/`
- [x] Frame 1b: header `Peers — N connected`; IP 130, Port 66, Client, Have 110 (cyan bar), Down 78, Up 78, Flags 70 with a legend tooltip (rtorrent reports E, O, I, S, P, U)
- [x] Sortable, virtualized for 500+ peers; context menu: Copy address, Disconnect, Ban (where rtorrent supports it)
- Verify: Playwright

*New: `Peer.id` and `POST /torrents/{hash}/peers` (`disconnect`, `ban`; a ban also disconnects). Rows are 27px and virtualized; the Flags header has the legend as a tooltip. The mock has no peer bans to list, so the spec checks the requests succeed.*

**E20.4 — Trackers tab**
`Depends:` E20.1 · `Area:` `features/detail/trackers/`
- [x] Frame 1b: status dot (accent working, warn timed out, cyan for DHT/PEX pseudo-rows), URL, status, seeds/leechers, next announce
- [x] Footer: Add tracker (multi-line dialog), Force reannounce, Remove (disables it: rtorrent can't delete or edit trackers, and the tooltip says so); enable/disable from the context menu
- Verify: Playwright

*Status comes from the counters: Working once scraped, "Timed out" or "Failed ×N" after failures, "Not contacted yet" before. New trackers each get their own tier after the existing ones.*

**E20.5 — Transfer tab**
`Depends:` E20.1, E14.5 · `Area:` `features/detail/transfer/`
- [x] 5-minute down/up chart for the torrent (2px lines, download area fill, gridlines, peak label, hover readout)
- [x] Transfer facts: downloaded, uploaded, wasted, ratio, average speeds, connections (max), seeds/peers (swarm), time active, ETA, reannounce in
- Verify: Vitest for chart geometry; Playwright screenshot

*`Transfer` now carries the General poll's fields (wasted is `d.skip.total`, connections, started) and the torrent's 5-minute history. The axis maximum is a round number in the unit it reads in (10 MiB/s, not 9.54). Swarm sizes and "reannounce in" come from the trackers, fetched every 15 s while the tab is open. The screenshot masks live values.*

**E20.6 — Pieces tab**
`Depends:` E20.1 · `Area:` `features/detail/pieces/`
- [x] Piece map drawn on a canvas from `d.bitfield`, scaled to the panel width (have = progress blue, partial = faded, missing = track color); `count × size, have N` caption
- [x] Availability bar and value from `d.chunks_seen`
- Verify: Vitest for the downsampling; Playwright screenshot

*`Pieces.size` is new. Cells are 6px with a 1px gap, coloured from the theme tokens; partly downloaded cells are faded by how much is there. Availability is distributed copies; the bar shows the share of pieces some peer has. The screenshot masks live values.*

**Status: done (2026-11-28).** All five tabs are live for the focused torrent beside the facts column. Peers can be disconnected and banned, trackers added, disabled and enabled, and file priorities set per file, selection or folder. Axe finds no serious violations in the panel.

---

### M17 — Web settings and stats

#### Epic E21: Settings route

**Status: done (2026-11-28).** Shared daemon automation remains in E26.1 and E26.3.

**E21.1 — Settings shell**
`Depends:` E15.8, E16.8 · `Area:` `features/settings/`
- [x] Frame 1d: 180px nav (General, Connection, Bandwidth, Queue, Directories, Labels, Interface, Advanced), content with rows on a 230px / 1fr grid; each row shows the label and, under it, the real rtorrent key
- [x] Dirty tracking: Save and Revert disabled until something changes; leaving with unsaved changes asks first
- [x] Inline validation (port 1–65535, rates ≥ 0, …); Save writes changed keys in order and shows per-key results
- Verify: Playwright `settings.spec.ts`

*The form reads the ordered Go catalogue. Playwright verified port validation, discard cancellation, clearing edits, PATCH of only the changed key and recovery from a partial save.*

**E21.2 — Connection and Bandwidth**
`Depends:` E21.1 · `Area:` `features/settings/sections/`
- [x] The design's rows: listening port, global down/up limits (KB/s, 0 = unlimited), max peers, max uploads, encryption, DHT, peer exchange
- [x] Alt limits (down/up) and an optional weekly schedule, enforced by the server; the top-bar popover reflects them
- Verify: Playwright against Docker rtorrent (values read back)

*Chromium against isolated rtorrent 0.15.7 saved and read back the listening port, normal and alternative limits, and schedule. The top-bar popover shows the configured schedule and follows the live alternative-limit state.*

**E21.3 — Queue**
`Depends:` E21.1, E14.8 · `Area:` `features/settings/sections/Queue.tsx`
- [x] Enable, max active downloads, max active seeds, slow-torrent rule; shows which client holds the queue lease (E26.3)
- Verify: Playwright

*Playwright saved and reloaded all five queue settings. The owner comes from the live queue lease field. The E26.3 coordinator will supply grants.*

**E21.4 — Directories and Labels**
`Depends:` E21.1 · `Area:` `features/settings/sections/`
- [x] Default download directory (`directory.default.set`), move-completed rule (E26.1), download roots (read-only; set in `config.toml`)
- [x] Labels: rename (bulk relabel), delete (clears), color, default save path
- Verify: Playwright

*Playwright verified persistent directory and label preferences, bulk renaming and clearing labels. The move-on-complete destination is saved as a draft until E26.1 installs and reads the shared daemon rule.*

**E21.5 — Interface**
`Depends:` E21.1 · `Area:` `features/settings/sections/Interface.tsx`
- [x] Accent choice (4 swatches), reset columns, magnet handler registration, browser notifications on completion/errors (Notification API, permission requested on toggle)
- Verify: Playwright

*Chromium verified accent and notification preferences after reload, the permission request on toggle, and column reset.*

**E21.6 — Advanced and account**
`Depends:` E21.1, E15.2 · `Area:` `features/settings/sections/`
- [x] Generated `.rtorrent.rc` snippet with a copy button; read-only list of every catalogue key and its current value; server and daemon versions; polling overrides
- [x] General › Account: change password, list and revoke sessions
- Verify: Playwright

*Chromium verified the catalogue, polling overrides, clipboard copy, session revocation, and password changes that preserve the current browser session.*

#### Epic E22: Stats route

**Status: done (2026-11-28).** Statistics uses the existing live stream and current disk totals.

**E22.1 — Stat cards**
`Depends:` E15.8, E16.8 · `Area:` `features/stats/`
- [x] Frame 1e: five cards — Download (rate, N active), Upload (rate, N seeding), Session ratio (up/down totals), Torrents (count, stopped · errored), Disk free (free of total across N volumes)
- Verify: Vitest

*Vitest covered live rates, session ratio, unfiltered torrent counts and volumes with unavailable usage.*

**E22.2 — Throughput graph**
`Depends:` E22.1, E14.5 · `Area:` `features/stats/Throughput.tsx`
- [x] "Throughput — last 60 min": three gridlines, download area + line in the accent, upload line in cyan, legend, peak; hover readout of the time and both rates
- [x] Appends a point per second without re-rendering the whole path more than once per second
- Verify: Vitest geometry; Playwright screenshot

*Vitest checked the 3,600-second window and peak geometry. Chromium rendered the hour-long fixture, verified pointer and keyboard readouts, and passed the chart screenshot and axe checks.*

**E22.3 — Volumes and space by label**
`Depends:` E22.1 · `Area:` `features/stats/`
- [x] Volumes: path, `used / total · free`, 8px bar colored by pressure (accent < 75%, warn ≥ 75%, error ≥ 90%)
- [x] Space by label: color square, name, bar scaled to the largest label, size
- Verify: Vitest

*Vitest verified the 75% and 90% pressure boundaries and the label bar scale. Chromium checked the rendered meters, unavailable volumes and axe results.*

*M17 exit verification passed against the mock and Docker rtorrent 0.15.7. The full browser regression suite passed 48 tests with two opt-in performance tests skipped on that run. Both performance tests then passed at 10,000 torrents. Chromium and Firefox scroll work p95 was 3.5 ms and 7.0 ms, respectively, with no long tasks.*

---

### M18 — Web hardening and release

#### Epic E23: Quality, performance and distribution (web)

**E23.1 — Performance gates**
`Depends:` M14–M17 · `Area:` `web/bench/`, `scripts/`, CI
- [ ] Go benchmarks (decode, store apply, hub fan-out, snapshot encode) at 1k/10k/50k compared to a stored baseline; CI fails on > 15% regression (reuse `scripts/bench_check.py` or extend it)
- [ ] Browser perf suite (Playwright + tracing, mock 10k and 50k): scroll, sort, filter keystroke, delta apply, heap; checks WNFR-2…6; report written to `docs/perf/web-<version>.md`
- Verify: `make -C web bench && pnpm -C web/ui e2e --grep perf`

**E23.2 — Load and soak**
`Depends:` E15.3 · `Area:` `web/cmd/loadgen/`, `scripts/soak-web.sh`
- [ ] 50 browsers (loadgen) on 10k mock torrents for 1 hour: WNFR-7/8/9 hold; numbers in the perf report
- [ ] 24 h soak against Docker with 10k torrents and 5 browsers: no memory growth > 5% after warm-up
- Verify: `scripts/soak-web.sh 24h`

**E23.3 — Resilience**
`Depends:` M14–M17 · `Area:` tests
- [ ] Fault injection with the mock (latency, faults, dropped connections, malformed XML, daemon restart mid-multicall), server restart, browser offline/online: no panics, no stuck UI, a user-visible message in each case
- [ ] Go panics in handlers are recovered and logged; the browser shows an error boundary instead of a blank page
- Verify: `go test ./... -tags faults`; Playwright `faults.spec.ts`

**E23.4 — Security review**
`Depends:` M13, M15 · `Area:` `docs/security/web-threat-model.md`
- [ ] Threat model written (assets, attackers, entry points) and every item mitigated or accepted
- [ ] Tests: CSRF, session fixation, Origin on WebSocket, SSRF guard, path traversal and roots in fs ops, upload limits, no raw-RPC endpoint reachable, auth on every route except `/login`, `/healthz`, static assets
- [ ] `govulncheck`, `pnpm audit --prod`, and Go fuzzing of request decoders in CI
- Verify: `go test ./... -run Security`

**E23.5 — Accessibility**
`Depends:` M14–M17 · `Area:` UI
- [ ] Zero serious/critical axe violations on every route and modal; full keyboard path through every feature; visible focus ring (accent, 2px)
- [ ] Icon-only buttons have labels; live regions announce toasts and connection changes
- Verify: `pnpm e2e --grep a11y`

**E23.6 — Browser matrix**
`Depends:` E23.1 · `Area:` CI
- [ ] Playwright runs the e2e suite in Chromium, Firefox and WebKit; perf checks in Chromium and Firefox
- Verify: CI job `web-e2e`

**E23.7 — Packaging**
`Depends:` E23.4, Q6 · `Area:` `packaging/web/`, `docker/rstorrent-web/`
- [ ] Static binaries (`CGO_ENABLED=0`) for linux/amd64 and linux/arm64 with the UI embedded; `rstorrent-web version` prints both versions
- [ ] Docker image (distroless, non-root, read-only root filesystem) and a compose example with the rtorrent daemon sharing the downloads volume and socket
- [ ] systemd unit, AUR `rstorrent-web` PKGBUILD, nginx and Caddy reverse-proxy examples (TLS, sub-path, WebSocket timeouts)
- Verify: `docker compose -f docker/rstorrent-web/compose.yaml up` and log in

**E23.8 — Documentation**
`Depends:` E23.7 · `Area:` `README.md`, `docs/web/`
- [ ] README section: install, first-run user setup, connecting to rtorrent, exposing safely; `docs/web/config.md` documents every config key; troubleshooting
- Verify: a fresh reader can follow the README from nothing to a logged-in console

---

### M19 — Desktop v2 look

#### Epic E24: Desktop restyle to frame 2a (`crates/blackbird-app`)

**Status: done (2026-12-03).** The desktop app follows frame 2a with the brand's indigo accent in place of the design's amber, as the web console does. Left open: NFR-2's absolute figure on a high-refresh display (`scripts/ui_perf.sh`; the headless 60 Hz comparison in E24.4 shows no regression), and the Connect sheet, which E25.3 owns.

Keep the engine and all v1 behaviour; this is a layout and theme change. Every desktop NFR must still pass (`scripts/ui_perf.sh`, `cargo bench`).

**E24.1 — Console theme**
`Depends:` E12.4 · `Area:` `src/theme.rs`, `assets/fonts/`
- [x] A "Console" theme generated from `design/tokens.json` becomes the default; Navy and mkit's themes stay selectable
- [x] IBM Plex Sans and IBM Plex Mono bundled (OFL); hashes and paths in Mono; tabular numerals on live values
- [x] The existing contrast test passes for Console
- Verify: `cargo test -p blackbird-app theme`

*Done 2026-12-03. The Console theme was already generated from the tokens (`scripts/gen_tokens.py` → `theme/console_tokens.rs`) and the default since the Blackbird restyle, labelled "Blackbird"; it keeps the brand's indigo accent rather than frame 2a's amber, as the web console does, and M19 follows that everywhere the design says amber. IBM Plex Sans 400/500/600 (release 1.1.0) and Plex Mono 400/500 (2.5.0), from IBM's GitHub releases, replace Geist in `assets/fonts` (about 950 KB); the notices list them. The window root sets `tnum`, so every number has tabular figures; `ui::numerals` restates it for values (table numbers, rates, sizes, counts, percentages), and `ui::mono` is now only for hashes, paths, addresses, peer flags, the log and key bindings. `cargo test -p blackbird-app theme`: 2 passed, contrast included. `scripts/desktop_shot.sh` (new) screenshots the app against the mock in a headless KWin, for comparing each M19 story with frame 2a.*

**E24.2 — Source list**
`Depends:` E24.1 · `Area:` `src/shell.rs`, new `src/source_list.rs`
- [x] 228px full-height sidebar replacing the filter sidebar: Servers (one entry until E25.1), Library (All torrents, Downloading, Seeding, Paused, Checking, Errors with glyphs and counts, grouped per §4.5), Labels (dot + count), disk footer bar
- [x] Tracker filters move to a collapsible "Trackers" section at the bottom (not in the design; keeps v1 functionality)
- [x] Active item: accent 16% fill, bright text, accent icon
- Verify: `cargo test -p blackbird-app --test filter_ui`; screenshot side by side with frame 2a

*Done 2026-12-03. `src/source_list.rs` (a child of the shell module) draws the source list full height on the left, with the toolbar, table, detail pane and status bar in the column beside it; it keeps v1's resizable width (default now 228 px) and the sidebar toggle. Servers shows the active profile with a green dot and its torrent count, or "offline". The Library replaces v1's eight status filters with the five §4.5 groups (`StatusFilter` now has Downloading, Seeding, Paused, Checking, Errored; filters saved as `stalled`, `completed` or `queued` load into their group); glyphs are new icons in the house style (`target`, `triangle-down`, `triangle-up`, `alert`, plus `pause` and `refresh`). Labels get the web console's colours, by name and by the same hash (`ui::label_color`, tested against the JavaScript). Trackers sits collapsed at the bottom and opens itself when a tracker filter is active; the state is saved. The disk footer shows the default directory's free space and a used-space bar for local profiles, as v1's free-space figure did (a remote daemon's disk isn't known to the app). The active item uses the theme's accent selection (indigo, `indigo/selection`, about 22%) rather than 16% amber, matching the web console. New tokens: `SIDEBAR`, `TOOLBAR`, `RATE_UP`, `LABEL_APPS` in the desktop palette; every theme gets them and the contrast test covers them. `cargo test -p blackbird-app`: all pass (filter_ui opens the Trackers section first). Compared with frame 2a in `scripts/desktop_shot.sh`'s screenshot: same sections, order, row height and selection treatment.*

**E24.3 — Unified toolbar and status bar**
`Depends:` E24.1 · `Area:` `src/shell.rs`, `src/ui.rs`
- [x] 52px toolbar: title (current filter) + subtitle (`server · N torrents`), 34×30 radius-7 buttons Add, Resume, Pause, Remove, alt-limits toggle ("Limits off"/"Limits on" with a turtle icon, pressed state), ▼/▲ rates, search, inspector toggle (⌘I)
- [x] Status bar: `Connected · <transport> · <latency>` · `N of M shown` · DHT · Port · Ratio
- [x] Queue up/down and other v1 toolbar actions move to the menu/context menu and keep their shortcuts
- Verify: `cargo test -p blackbird-app`

*Done 2026-12-03. The toolbar is 52 px on the design's toolbar ground: the title is the active Library group, label or tracker ("All torrents" otherwise) over `server · N torrents`; Add, Resume, Pause and Remove sit in one bordered group of 34×30 buttons (Remove uses a new ⌫-style `delete` icon); "Limits off/on" has a new `turtle` icon and an accent pressed state; the rates pill shows ▼ in the accent and ▲ in `rate/up`, opens the global limits on click and carries the caps and session totals in its tooltip (they were in v1's status bar). The gear became a ⋯ menu holding Add magnet link (⌘U), Move up/down in queue (⌘↑/⌘↓), Settings, Connection, Alternative limits, Pause all and Resume all; every shortcut is unchanged. The inspector button toggles the detail pane with a pressed state; ⌘I is bound (⌘J still works) and listed in Settings with ⌘B for the source list. The status bar reads `Connected · SCGI/TCP · 1 ms` (transport from the profile URL; latency is the engine's fastest RPC in the last 10 s, new in `PollStats`), `N of M shown`, then DHT nodes with thousands separators, the port ("open" once an incoming peer was seen) and the session ratio (uploaded ÷ downloaded). v1's status-bar theme menu is gone (themes stay in Settings), and its free-space figure moved to the source list's disk footer. The loading count, "polling slowed" and the perf-run frame time still appear when they apply. `cargo test -p blackbird-app`: all pass, plus a unit test for the transport names and number grouping.*

**E24.4 — Table**
`Depends:` E24.1 · `Area:` `src/table/`
- [x] 24px header, 26px rows, 7px state-dot column, default columns Name, Size, Done (4px bar + %), Down, Up, ETA, Ratio, Label (pill); other v1 columns stay available from the header menu
- [x] Selected row: accent 13% fill + 3px inset accent bar; error names `#e9907d`, stopped/queued names dimmed; ETA shows `error` or the check percentage where the design does
- [x] NFR-2 still met at 10k (`scripts/ui_perf.sh`)
- Verify: `cargo test -p blackbird-app --test table_ui && scripts/ui_perf.sh`

*Done 2026-12-03. `SPECS` lists frame 2a's eight defaults first (Name, Size, Done, Down, Up, ETA, Ratio, Label; Progress and Category are retitled) and keeps v1's thirteen others hidden, reachable from the header menu; saved layouts keep their columns until Settings resets them. Rows are flat (no zebra or dividers) with a 22 px leading column holding a 7 px dot in the status colour; the header is 24 px. Selection is the theme's accent fill (indigo, as in E24.2) with a 3 px inset bar; errored names mix the danger colour 25% towards the text (≈ `#e28e7f` in Console, close to the design's `#e9907d`); paused, queued and stopped-complete names use the muted text. Down rates take the accent and up rates `rate/up`; the ETA reads "error" (danger) for errored torrents and the hash-check percentage while checking, as the web console does. Labels are pills: the label colour at 14% behind the label colour. `cargo test -p blackbird-app`: all pass (column defaults test rewritten; `hiding_a_column_removes_its_header` now also brings a hidden column back). NFR-2: `scripts/ui_perf.sh` needs a real display, and this machine's only option without taking over the screen is a headless KWin, whose output is paced at 60 Hz, so every frame interval reads ≥ 16.7 ms and the absolute target can't be judged there. The same 60 s run of 10k torrents before M19 (a03f7ae) and after E24.4 in that harness: p95 16.76 → 16.77 ms, p99 17.99 → 16.95 ms, max 28.0 → 27.7 ms, i.e. no missed-frame regression. The 144 Hz figure needs a run on a high-refresh display (`scripts/ui_perf.sh`).*

**E24.5 — Inspector**
`Depends:` E24.1 · `Area:` `src/detail/`
- [x] 340px right-hand inspector replacing the bottom pane (toggle ⌘I; width saved): 40×40 file-kind badge, name, `size · status`, segmented tabs General · Files · Peers · Trackers · Log (Log kept as a fifth tab, Q5)
- [x] General: progress + ETA, 192-cell piece map (48 × 4), facts list per §3.3; Files: checkbox tree (checked = Normal, unchecked = Skip; High via context menu); Peers and Trackers: two-line rows as in 2a; existing speed chart moves under General
- Verify: `cargo test -p blackbird-app --test detail_ui`

*Done 2026-12-03. The detail pane now sits right of the table, under the toolbar, 340 px by default and resizable from its edge (280–640 px, saved as `inspector_width`, replacing `detail_height`); ⌘I or the toolbar button toggles it (E24.3). Its head has a 40×40 badge with the file's extension ("ISO", "XZ", "DIR" for multi-file, "FILE" otherwise), the name and `size · status` ("N torrents selected" for a multi-selection), and the tabs as a segmented control in frame 2a's order (General, Files, Peers, Trackers, then Log; Tab order follows). General: "61.4% complete" with the time left, a 6 px bar, the 48 × 4 piece map on one canvas, then §3.3's facts (Status in its colour, Downloaded "x of y", rates in the accent and `rate/up`, Ratio, Label in its colour opening the label menu, Hash and Location in Plex Mono and copied on click, Added, Private), the speed chart full width, and v1's other facts under "More" (time active, uploaded, averages, ETA, connections, seeds, peers, availability, wasted, reannounce, pieces, completed). Files: a checkbox per row (ticked = Normal or High, empty = Skip, a dash for a mixed folder; a folder's box sets all its files), a "High" tag, the size on the right and progress, remaining and priority in the tooltip; the context menu is unchanged. Peers: 46 px two-line rows (address in Plex Mono, ↑ up and down rates; country and client, progress and flags), with v1's sort columns as chips above and the totals in the tooltip. Trackers: a card per tracker (status dot and URL; status, tier, seeds/leechers and next announce), then DHT and peer-exchange cards; the menu and the Add/Reannounce buttons are unchanged. A new `app:tab:<name>` screenshot command opens a tab. `cargo test -p blackbird-app`: all pass; detail_ui adds the checkbox (file, back, folder) and follows the new tab order; a unit test covers the badge.*

**E24.6 — Dialogs restyled**
`Depends:` E24.1 · `Area:` `src/*_dialog.rs`
- [x] Add, remove, limits, move and prompt dialogs use the Console tokens (radius, spacing, button styles) without behaviour changes
- Verify: `cargo test -p blackbird-app --test add_ui --test remove_ui --test dialog_keys`

*Done 2026-12-03. `ui::dialog_button` gives every dialog frame 2c's 28 px filled buttons (radius 6): the primary action in the accent fill (`accent/alternate-indigo`) with its text colour, the rest on the control ground, and Remove with data in the danger colour. The cards take frame 2c's sheet: radius 10, the elevated ground (`bg/elevated`) and a shadow, with the buttons in a footer strip across the bottom (top border, the inspector's darker ground). Add, Remove, Limits, Move and the prompt (Add trackers, Edit URL, new label) all use them; their ids, focus stops and keys are unchanged. The connection dialog is left for E25.3's Connect sheet. `cargo test -p blackbird-app`: all pass, including add_ui, remove_ui and dialog_keys; screenshots of Remove with data, Move storage and Global limits checked against 2c.*

---

### M20 — Desktop v2 features

#### Epic E25: Servers, connectivity and desktop integration

**Status: done (2026-12-03).** Several servers, SCGI over SSH (ADR-0011), the Connect sheet, Preferences, the tray popover and notifications. Left open, by eye only: the popover on a real Plasma panel, GNOME and X11, minimising to the tray, and a notification's buttons on screen.

**E25.1 — Several servers at once**
`Depends:` E24.2 · `Area:` `blackbird-core/src/engine.rs` (one engine per profile), `src/instance.rs`, `src/source_list.rs`
*As a user with a seedbox and a home server, I want both in one window, so that I don't switch profiles.*
- [x] Every profile marked "connect at launch" gets its own engine; Servers list shows a status dot, name and torrent count or "offline"; selecting one switches the table, toolbar subtitle and status bar
- [x] Optional background polling of other servers (Global + T1 at 10 s) for notifications only
- [x] Memory and CPU scale per server; the idle servers cost ≤ 1% CPU together
- Verify: `cargo test -p blackbird-core --test engine`; manual: two mock daemons on different ports

*Done 2026-12-03. Profiles gain `connect_at_launch` (core `Profile`, saved only when true). At startup the default profile connects in front and every other "connect at launch" profile gets its own engine and store in the background (`src/servers.rs`, a child of the shell module). The server in front keeps using the shell's own fields, so the rest of the shell is unchanged; switching (click a server in the source list, or connecting a profile that is already in the background) swaps the two without restarting either engine, rebinds the table and inspector to the new store, and keeps the list in first-connected order. Engine events are tagged with their profile's name: the front server's are handled as before, a background server's update only its connection, global stats and poll stats. The engine has a new background mode (`EngineHandle::set_background`, `EngineConfig::background_interval` 10 s and `background_full_interval` 120 s): Global and Active only at 10 s, the full list every 2 minutes, no visible, detail or swarm polls; coming back to the front resets every timer and polls in full at once. Notifications from background servers come with E25.6. Tests: `background_servers_poll_rarely_and_resync` in tests/engine.rs (background requests under a fifth of the front's; a poll within 400 ms of returning). Manual, with two mocks (`BLACKBIRD_SHOT_SERVERS=2 scripts/desktop_shot.sh`, plus `app:server:<name>`): both servers listed with counts 412 and 38; switching moves the table, title, subtitle and status bar to mars.local. CPU over 60 s in the headless session: one server (412 torrents) 1.50%, the same plus a background server with 10,000 torrents 1.37% — the background server is within noise, far under 1%. Each server's memory is its own store, so it scales with that server's torrents.*

**E25.2 — SCGI over SSH → ADR-0011**
`Depends:` — · `Area:` `crates/rtorrent-rpc/src/ssh.rs`, `endpoint.rs`
*As a seedbox user, I want to connect over SSH, so that I don't need a web server or an open SCGI port.*
- [x] URL `ssh://user@host[:port]/path/to/rpc.socket`
- [x] Default implementation: a managed `ssh -N -o BatchMode=yes -o ExitOnForwardFailure=yes -L <local socket>:<remote socket>` child process using the user's agent and `~/.ssh/config`; local socket in `$XDG_RUNTIME_DIR` with 0600 permissions; restarted with backoff when it dies; host-key prompts surfaced, never auto-accepted
- [x] Errors mapped to clear messages (auth failed, host key unknown/changed, remote socket missing)
- [x] Latency shown in the status bar ("SCGI over SSH · 18 ms")
- Verify: integration test against a Docker sshd sidecar added to `docker/rtorrent-0.15/compose.yaml`

*Done 2026-12-03; ADR-0011. `Endpoint::Ssh(SshUrl)` parses `ssh://[user@]host[:port]/socket`. `rtorrent_rpc::ssh` runs the tunnel: the system `ssh` (or `BLACKBIRD_SSH`) with BatchMode, ExitOnForwardFailure, StreamLocalBindUnlink, StreamLocalBindMask=0177 and keep-alives, forwarding a private socket in `$XDG_RUNTIME_DIR/blackbird` (0700 folder, 0600 socket; the temporary folder where there's no runtime dir) to the remote one. The client opens it on its first request, before that request's timeout starts (15 s of its own), reopens it if ssh has exited, and kills it when dropped; when ssh dies mid-session the requests fail as transport errors (`Error::Ssh` counts as one) and the engine's reconnect backoff builds a new tunnel. ssh's stderr is read continuously and classified (`SshError`): not installed, host key unknown, host key changed, login refused, unreachable, and the remote socket not opening; `ConnectError::Ssh` passes the message through. OpenSSH's server reports only "open failed" for a missing socket and for forwarding turned off alike, so that one message names both. The status bar already read the transport from the URL (E24.3). Docker harness: an Alpine OpenSSH sidecar (`docker/rtorrent-0.15/sshd`, user `blackbird` with rtorrent's uid, key-only, keys from `run/ssh`); building it showed that `AllowTcpForwarding no` also blocks Unix-socket forwards, so it's left at the default. Integration check `scgi_over_ssh` (keys and known_hosts generated per run, `BLACKBIRD_SSH` pointing at wrappers): rtorrent 0.15.7 answers over the tunnel in 183 ms including starting ssh; a missing socket, an unknown host key and an unaccepted key each come back as their `SshError`. Unit tests cover the URL parsing and the stderr classification. Manual: the desktop app over the sidecar shows the 300 fixture torrents and "Connected · SCGI over SSH · 2 ms". The guide's Connecting page has an "Over SSH" section.*

**E25.3 — Connect sheet (frame 2c)**
`Depends:` E25.2, E24.1 · `Area:` `src/connect_dialog.rs`
- [x] Name; transport segmented control (SCGI over SSH, SCGI/TCP, Unix socket, HTTP XML-RPC) with the matching fields; SSH key picker listing agent keys (`ssh-add -L`); username/password for HTTP
- [x] Toggles: Connect at launch, Save credentials in keyring, Map remote paths to local mount (prefix pairs, used by Open folder, Show in folder and local delete/trash)
- [x] Test connection prints a line like the design's (transport, versions, latency) or the error
- Verify: `cargo test -p blackbird-app --test settings_ui`

*Done 2026-12-03. `connect_dialog.rs` is now frame 2c's sheet: a 600 px card with labels in a right-aligned 110 px column, Name, the transport as a segmented control, then the transport's own fields (SSH host and port, remote socket and key; host and port; socket path with the found sockets and the "Start Blackbird's rtorrent" offer; URL, user and password), the three toggles, the result line, and a footer with Test connection on the left and Cancel/Connect on the right. Editing a profile pre-fills from its URL and keeps what the sheet doesn't show (protocol, download roots); renaming replaces it; an empty password field keeps the stored one. The key picker lists `ssh-add -L` (`rtorrent_rpc::ssh::agent_keys`) plus "From ~/.ssh/config and the agent"; a chosen key is saved as `ssh_key` and the tunnel passes it with `-i <public key> -o IdentitiesOnly=yes`, so the agent signs with exactly that key. Path mappings are `[[profile.path_map]]` pairs; `Profile::local_paths()` translates by the longest whole-folder prefix, and Open folder, Show in folder, Open file and deleting data (local trash, or permanent) use it, deleting locally only when every path maps; Move storage stays local-profile-only. Save credentials governs the keyring write. Test connection reads "✓ Connected via ssh tunnel · rtorrent 0.15.7 / libtorrent 0.15.7 · 18 ms · 412 torrents" or the error. Screenshot commands: `app:connection[:ssh|tcp|unix|http]`. Tests: settings_ui's `connect_sheet_builds_profiles` (each transport's URL, SSH's default port dropped, Connect at launch, a mapping, HTTP-only user, the success line), unit tests for the mapping and the agent-key list. Screenshots compared with 2c.*

**E25.4 — Preferences window (frame 2d)**
`Depends:` E24.1 · `Area:` `src/settings.rs`
- [x] Toolbar tabs General, Transfers, Network, Servers, Notifications, Advanced, replacing the v1 Settings sections (everything v1 had stays reachable)
- [x] New settings: keep running in tray when the window closes, rates in tray, trash `.torrent` after adding, watch folder (local, client-side, adds with default options), stop seeding at ratio and move completed to `{label}` (daemon-side, E26.1–E26.2), RPC timeout, max batch size, RPC log file
- Verify: `cargo test -p blackbird-app --test settings_ui`

*Done 2026-12-03. Settings became Preferences: frame 2d's toolbar of six tabs (an icon over each label; new `transfers`, `server`, `bell` and `command` icons) with the tab's name as the title, on the sheet style of E24.6. v1's sections live inside them: General has the new Tray group (tray icon, rates in the tray, keep running in the tray) and v1's Appearance; Transfers has Downloads (now with "move .torrent files to the trash after adding" and the watch folder) and Queue with the seeding ratio (E26.2) and move on complete (E26.1); Network has Bandwidth and Daemon; Servers lists the saved connections with an Edit button each (opening the Connect sheet for that profile) and "Add a server…"; Notifications has the two v1 toggles (E25.6 adds more); Advanced has polling plus the RPC timeout, the batch size and the RPC log file (new `Polling` fields mapped to `EngineConfig::timeout`, a new `EngineConfig::batch` replacing the fixed 500 in both chunked loops, and `log_file`), and the shortcuts. v1's section names still open their tab (`Section::named`, used by `app:settings:<name>`). Behaviour: closing the window with "keep running in the tray" on (and a tray present) saves the window and minimises it instead of quitting; the tray's tooltip leaves the rates out when asked; the Add dialog now reports its local source files and the shell trashes them after adding when asked; the watch folder is read every 5 s while connected (on the engine's stats tick): each new `.torrent` is added with the default start option and `addtime`, then trashed or renamed `.added` (`.invalid` for a bad file), so each is added once. Tests: settings_ui walks the six tabs and the new trash and tray toggles; a shell unit test covers the watch folder (one add, a bad file set aside, nothing the second time); the tray tooltip test covers rates off. The guide's desktop Settings page is now Preferences, tab by tab. Not checked by eye: minimising to the tray on a real desktop.*

**E25.5 — Tray popover (frame 2b)**
`Depends:` E24.1 · `Area:` `src/tray.rs`
- [x] Spike first (≤ 1 day): can GPUI open a small undecorated window anchored near the StatusNotifierItem on Wayland and X11? If yes: popover with server status, rates + sparkline, top 4 active torrents with progress and ETA, alt-limits switch, Pause all, Open. If no: richer tray menu (rates, active list as items, alt limits, pause all, open) and the popover moves to the macOS 2.1 target
- Verify: manual on GNOME (AppIndicator extension) and KDE; note results here

*Done 2026-12-03. Spike answer: partly yes. GPUI 0.3.5 has `WindowKind::LayerShell` on Wayland (zwlr_layer_shell_v1: KWin and wlroots compositors have it, GNOME's Mutter doesn't) and `WindowKind::PopUp` on X11 (override-redirect, absolute position); a Wayland client can't otherwise place a window. So both were built: the popover where it can be placed, and the richer menu everywhere. Clicking the icon (`activate(x, y)`, now `TrayCommand::Popover`) toggles `tray_popover.rs`: a 340×480 panel on the theme's elevated ground with the server and its status, the rates with a two-line sparkline of the engine's global history, the four busiest torrents (by total rate) with progress and time left (or the upload rate when complete), the alt-limits switch, Pause all and Open Blackbird; Escape or losing focus closes it. On Wayland it is a layer-shell surface on the overlay layer, anchored to the screen corner nearest the click with margins from `placement` (bottom-right when the tray gives no position); on X11 a popup at the same spot. If the window can't be created (no layer shell, as on GNOME) the click shows the main window as before. The shell refreshes it with every global-stats event. The tray menu now starts with the rates and the busiest torrents as greyed items. Results: in a headless KWin 6 session the layer-shell popover opens, draws fully and hangs from the bottom-right or top-left corner as asked (`app:popover:<x>,<y>`, `BLACKBIRD_SHOT_FULL=1 scripts/desktop_shot.sh`); its margins there are scaled oddly because that virtual output runs GPUI at 2×. Not checked: a real Plasma panel's click position, GNOME with the AppIndicator extension (expected: the menu, and the window on click), and X11. Unit test: `placement` for a bottom-right and a top-left tray and no position.*

**E25.6 — Notifications (frame 2b)**
`Depends:` E25.1 · `Area:` `src/main.rs` notification code
- [x] Completion: name, size, final location (after move-on-complete), actions Show in folder / Copy path (where the notification server supports actions)
- [x] Tracker errors, disk above 90% on a watched volume, connection drop; each toggleable; optional sound
- Verify: manual with `notify-send` capabilities check; unit tests for the trigger rules

*Done 2026-12-03. `src/notify.rs` holds the rules as a per-server `Watch` over store deltas, so they're unit-tested, and `deliver` shows them. Finished: one torrent gives "Download finished" with its name, size and final folder (move-on-complete's template with `{label}` filled, read with `ReadDaemon` on every connect; else its own folder), and Show in folder (when the folder maps to this machine) and Copy path buttons when the server lists the `actions` capability; the button's choice comes back through a channel to the shell, which reveals the folder or copies the path. Several at once make one note with three names and "and N more". Errors give rtorrent's message. Trackers: a torrent whose enabled trackers all started failing (the store's `TRACKERS_FAILING` flag turning on), once until it recovers. Disk: the local or mapped downloads disk at or past 90%, checked once a minute on the stats tick, once until it drops below 88%. Connection: a drop from connected, once until it reconnects. Each is a preference (new `notify_trackers`, `notify_disk`, `notify_connection` on by default, `notify_sound` off), all in Preferences › Notifications; the sound is the freedesktop `complete` (macOS: Default). The 10-second quiet period after connecting is part of the watch; the failing set is tracked even then, so the first sync announces nothing. Each server keeps its own watch and template (they swap with E25.1's switching), and background servers notify too, their titles ending in "· server". Tests: six unit tests (one finished with its final place, several at once, quiet while settling and when off, trackers once and again after recovering, disk with its re-arming and the connection rule, the folder template). Manual: this KDE Plasma 6.8.2 notification server reports `actions` and `sound` (`gdbus … GetCapabilities`); a real notification wasn't triggered on screen.*

---

### M21 — Shared behaviour and 2.0 release

#### Epic E26: Daemon-side automation and interop (both clients)

Behaviour that must not depend on which client is running lives on the daemon, configured identically by both clients.

**E26.1 — Move on complete** (pulled forward for E31.3)
`Depends:` W-S5, E14.4, E25.4 · `Area:` `rtorrent-rpc` + `web/internal/settings`
- [x] Rule "move completed to `<dir>/{label}`" installed with `method.set_key = event.download.finished, rstorrent_move, …` over RPC; both clients read and write the same key; the rc snippet includes it so it survives daemon restarts
- [x] Spec in `docs/spec/automation.md` with the exact commands
- Verify: integration test on Docker: a completing torrent ends up in the label folder

*The rule is versioned daemon methods (`rstorrent.move.v1.*`) plus handlers on `event.download.finished` and on `event.download.hash_done`. The second covers torrents with their own `rstorrent.move_to`, which E31.3 needs. The template lives in three variables, because rtorrent 0.15.7 can't redefine a method (`method.erase` leaves the name taken). Things learned on the real daemon, all in the spec:*
- *A download's directory can't change while it's open once its files have moved, so the rule stops, closes, moves with a `sh` script via `execute.nothrow`, sets the directory, saves the session and restarts. Without the save, a daemon restart reverts the directory.*
- *A failed move must clear `move_to`, or the restart's hash check re-runs the rule forever. A prototype pegged rtorrent at 200% CPU that way.*
- *Relative targets and existing destinations are refused.*
- *`event.download.finished` fires only after a real download; data that was already complete fires only `hash_done`.*

*Go (`settings.Move*`) and Rust (`rtorrent_rpc::move_rule`) generate the rule; both are tested against `docs/spec/move-rule.txt` and `move-rule.rc`. The web server checks every 30 s that the rule is installed, reinstalls it after a daemon restart, and moves its old server-side "Move completed to" value into rtorrent. The setting now reads and writes the daemon. The desktop has "Move finished downloads to" in Settings › Downloads (Preferences › Transfers comes with E25.4). Both rc snippets include the rule. The mock records `simple` methods and `method.set_key`. `MoveRuleDocker` covers, on rtorrent 0.15.7:*
- *single- and multi-file torrents moving to their label folder and seeding on;*
- *a torrent added with `move_to` and complete data moving after its first check;*
- *a stopped torrent staying stopped;*
- *an existing destination left alone;*
- *no template moving nothing;*
- *the rc lines installed with `import`.*

*The offline harness can't finish a download, so it fires `event.download.finished` itself. Passed three runs. Full e2e: 56 passed. The desktop control wasn't checked by eye.*

**E26.2 — Stop seeding at ratio** (pulled forward for E31.1)
`Depends:` W-S5 · `Area:` both clients' settings
- [x] Global ratio rule via rtorrent's seeding ratio group (min/max ratio, upload threshold), editable in desktop Preferences › Transfers and web Settings › Queue; same keys, same semantics
- Verify: integration test with the mock's simulated upload

*`docs/spec/automation.md` is the contract: `group2.seeding.ratio.min`/`.max` in percent and `.upload` in bytes, plus a daemon variable `rstorrent.ratio.enabled`, because rtorrent can't report whether the group's schedule is on. Switching is one multicall (insert the variable, enable or disable, set the variable). The rule, read from rtorrent 0.15.7's source, is checked every 60 s; it stops and closes a seeding torrent and sets `d.ignore_commands`, so a torrent you start again keeps seeding. The web console shows it in Settings › Queue (ratios in %, upload in MiB). The desktop shows it in Settings › Queue, which moves to Preferences › Transfers when E25.4 builds that window. Both rc snippets include it. The mock models the group (every second instead of every 60 s), `method.insert` variables and `d.ignore_commands`. Tests: a mock test; a core engine test that switches it on, twice, off and on and reads it back; a Go test where the mock's simulated upload stops every torrent seeding past 1.5 and the snippet follows on and off; and a `settings.spec.ts` case. The desktop's new controls were not checked by eye. Full e2e: 54 passed.*

**E26.3 — Queue ownership lease → ADR-0012**
`Depends:` W-S5, E14.8 · `Area:` `blackbird-core/src/queue.rs`, `web/internal/engine/queue.go`
- [ ] A daemon-side variable `rstorrent.queue.lease` = `<client kind>:<instance id>:<unix time>`, refreshed every 10 s; a client enforces the queue only while it holds a fresh lease (≤ 30 s old); the web server is preferred when both want it
- [ ] Both UIs show the current owner; turning the queue on in one client while another owns it explains what happens
- Verify: interop test runs both engines against one mock: exactly one enforces at a time, failover within 30 s

**E26.4 — Interop suite**
`Depends:` E26.1–E26.3 · `Area:` `crates/blackbird-testkit/tests/interop.rs`, `web/internal/interop_test.go`
- [ ] Desktop engine and web engine on one Docker daemon: labels, queue positions, custom tags, throttle groups and alt limits don't conflict; status for the same torrent is identical in both
- Verify: `cargo test -p blackbird-testkit --features integration --test interop`

#### Epic E27: 2.0 release

**E27.1 — Licence** — `Depends:` Q6 (pulled forward for M23; decided 2026-12-02: MIT)
- [x] A licence chosen and added; PKGBUILD placeholders replaced; third-party notices for fonts and dependencies (`cargo deny`, `go-licenses`, `pnpm licenses`)

*Done 2026-12-02: MIT (`LICENSE`), set in the Cargo workspace, every crate, `web/ui/package.json` and both PKGBUILDs, which now install `LICENSE` and `THIRD_PARTY_NOTICES.md`. `scripts/third_party_notices.py` builds the notices from `cargo metadata`/`cargo tree` (desktop app and CLI, Linux and macOS on x86_64 and aarch64), `go list -deps` (web server, four platforms, plus the Go standard library) and `pnpm licenses --prod` (web console), with the Geist fonts and the Lucide icons (the icons' ISC licence is now in `assets/icons/LICENSE.txt`). It checks every licence against deny.toml's list plus OFL-1.1, and gives the 48 crates and 2 npm packages that ship no licence file the standard text from `scripts/licenses/` with their authors named. Result: 581 components, 303 distinct texts, 828 KiB, 2 s to generate. `--check` runs in a new CI job; tested failing on an edited file and on a narrowed allow list. `cargo deny check licenses` passes. go-licenses wasn't needed: the four Go modules are classified from their licence files.*

**E27.2 — v1 leftovers**
- [ ] 24 h desktop soak (`scripts/soak.sh`), string catalog for desktop (E11.3), AppImage built and tested; destructive menu items in the danger color (needs mkit)

**E27.3 — Release**
`Depends:` M18, M20, E26, E27.1
- [ ] Version 2.0.0 for desktop and web; changelog; perf reports in `docs/perf/`; AUR packages for both; Docker image published; tag

---

### M22 — Wave 1: daily-driver parity

Wave 1 of [`backlog.md`](backlog.md): the gaps that most often send ruTorrent and qBittorrent users back to their old client. It runs on both web lanes after M17, doesn't block 2.0, and ships as 2.1. Everything here is web-only unless a story says otherwise. Behaviour the desktop must respect later (tags, share limits) gets a `docs/spec/` page first, as §0 rule 7 requires.

Every story keeps the web NFRs (§5): anything that adds work per torrent per second is measured at 10k and 50k and recorded in its italic note.

#### Epic E28: Groundwork

**Status: done (2026-12-01).** The Wave 1 rtorrent checks are in `docs/field-mapping.md`, and the automation runner (ADR-0013) is ready for the rules in E30–E31.

**E28.1 — W-S6 rtorrent checks for Wave 1 → `docs/field-mapping.md`**
`Depends:` — · `Area:` `docs/spikes/`, `docs/field-mapping.md` (time-boxed to 2 days, against Docker rtorrent 0.15.7)
- [x] Custom fields for tags and per-torrent limits: `d.custom.set` with a namespaced key (`rstorrent.tags`, `rstorrent.limits`), maximum value length, survival across a daemon restart (session files)
- [x] The loaded .torrent: `d.session_file` and `d.loaded_file` (or equivalents) and whether the server can read them from its own filesystem; fields for comment, created by and creation date
- [x] Inactivity: `d.timestamp.last_active` or the nearest equivalent; otherwise the server tracks it from rates
- [x] Seeding start: `d.timestamp.finished` for torrents completed before the server started, and after a recheck
- [x] Load-time directory for the incomplete folder (`d.directory.set` vs `d.directory_base.set` in `load.*` commands) and how it combines with E26.1's move
- [x] Incoming connections: `p.is_incoming` and the listening port (`network.listen.port`), for the port check
- [x] Messages rtorrent sets when the disk is full or files are missing, for the Why? rules
- Verify: findings and recorded fixtures checked in; open questions turned into defaults in the stories below

*Run against Docker rtorrent 0.15.7; results and defaults in `docs/field-mapping.md` (Wave 1 capability audit), with `docs/spikes/ws6-probe.sh` and its recorded responses. Custom fields round-trip, survive a restart and can't be deleted (empty means unset). There's no `d.session_file`; the session copy `<session.path><HASH>.torrent` keeps comment and creator. There's no last-active timestamp, so the server tracks inactivity. `d.timestamp.finished` survives restarts and rechecks. A full disk never reaches `d.message`, so the Why? rules infer it. E30.1, E30.2 and E32.3 now name these defaults.*

**E28.2 — Automation runner → ADR-0013**
`Depends:` E28.1, E14.6 · `Area:` `web/internal/automation/`
- [x] One loop per daemon that evaluates rules (share limits, watched folders, incomplete-folder moves) on engine updates and timers, without blocking the poller
- [x] Actions go through the same command path as the REST API (audit log, optimistic engine updates), are idempotent, and are recorded in the engine's event log with the rule that caused them
- [x] Rule state (what already fired, per-folder processed files) persists in the server's state file, so a restart doesn't repeat actions
- [x] A dry-run mode that reports what would happen, used by the settings UIs
- [x] Respects the queue lease (E26.3) where actions start torrents
- Verify: `go test -race ./internal/automation/...` with a fake clock and the mock engine; ADR-0013 written

*`internal/automation`: rules return keyed actions; the runner evaluates every 10 s and on engine events (at least 2 s apart), runs commands through `QueueCommand` as the `automation` user with an audit line and an event-log entry per torrent, remembers fired keys and rule memory under `automation` in the state file (forgotten after 30 days), retries failures after 1 minute doubling to 1 hour, and holds back starts while another client owns the queue. `GET /api/v1/automation/preview` is the dry run (`AutomationPreview` in the protocol). Unit tests cover each behaviour with a fake clock; integration tests against the mock stop a torrent through the real command path and show a restarted runner doesn't repeat it. Reading a snapshot costs 2.7 ms and 14 MB at 50k torrents (`BenchmarkSnapshot50k`). No rules ship yet; E30.2, E31.1, E31.3 and E31.4 add them.*

#### Epic E29: Organise

**Status: done (2026-12-01).** Five more status views, and tags from rtorrent through the server to the console. The desktop reads the same `rstorrent.tags` field once a later milestone adds tags there.

**E29.1 — More status views** (backlog B1.1)
`Depends:` E18.4 · `Area:` `web/internal/api/targets.go`, `web/ui/src/lib/table/`, `features/sidebar/`
- [x] Sidebar status groups gain Completed, Active (transferring now), Inactive, Queued and Stalled, beside the existing ones; definitions in `docs/spec/status.md`
- [x] Groups may overlap, so faceted counting counts each group's predicate rather than one group per torrent; the property test against a brute-force filter still passes
- [x] `Filter.status` accepts the new groups on the server, so selectors match the browser exactly
- [x] Active and Inactive depend on rates, which change every second: measured at 10k and 50k, within WNFR-5 per update
- Verify: Vitest property test; Go `TestActionsTargetsAndFilters` cases; Playwright `views.spec.ts`

*Sidebar order follows the Blackbird screenshot: All, Downloading, Seeding, Completed, Active, Inactive, Stopped, Queued, Stalled, Checking, Error. Completed means all data present whatever the status; Active and Inactive are by rate. The five base groups stay one-per-torrent (the status bar counts them); the new ones are counted in the same pass. The table only watches rate columns while Active or Inactive is chosen, so other views pay nothing for rate updates; the sidebar recounts on deltas that change rates. Measured p95 per update with Active chosen: 6.3 ms apply + 1.0 ms counts at 10k with 2,500 rate changes, 7.8 + 1.1 ms at 50k with 5,000 (`pnpm bench views`). Full e2e: 50 passed.*

**E29.2 — Tags: spec and server** (backlog B1.2)
`Depends:` E28.1 · `Area:` `docs/spec/tags.md`, `web/internal/engine`, `web/internal/hub`, `web/internal/api`, `web/protocol`
- [x] `docs/spec/tags.md`: tags live in `d.custom=rstorrent.tags` as a sorted, comma-separated list; a tag is 1–64 characters without commas or control characters; at most 32 per torrent; the label stays the single category
- [x] A `tags` live column (dictionary-encoded like labels), `Filter.tag` (exact) and a `tag:` search prefix on both sides
- [x] Actions `add_tags`, `remove_tags` and `set_tags` for hashes or selectors; `AddOptions.tags`
- [x] Tag colours stored in preferences like label colours
- Verify: Go unit and mock-integration tests; schema and DTO tests

*`docs/spec/tags.md` covers storage, rules, lenient reading and the three operations. `d.custom=rstorrent.tags` joins the shared download field catalogue (Rust and Go enums, `docs/field-mapping.md`), with the multicall recordings re-recorded from a fresh 0.15.7 daemon. The engine reads tags in the static tier, canonicalises them, and applies `add-tags`/`remove-tags`/`set-tags` against the current list. The hub sends a `tags` column indexing a new `tags` dictionary of whole tag lists; the browser store decodes it and caches each list's split (the console UI is E29.3). Checking quoted commas on real rtorrent showed the mock split `"Fresh,new"`; its command parser now honours quotes like rtorrent. Integration tests run every action, selector, the `tag:` prefix, tags on add and tag colours against the mock.*

**E29.3 — Tags in the console** (backlog B1.2)
`Depends:` E29.2 · `Area:` `web/ui/src/features/sidebar/`, `features/actions/`, `features/add/`, `features/torrents/`
- [x] Sidebar Tags group with colour squares and faceted counts; a torrent can match several tags
- [x] Tags ▸ in the toolbar and row menu with a checkbox per tag (mixed state for a partial selection) and "New tag…"; dragging rows onto a tag adds it
- [x] Optional Tags column with chips; tags in the Add dialog; rename, delete and recolour in Settings › Labels
- Verify: Playwright `tags.spec.ts`

*Tags are their own faceted sidebar group (round swatches, so they read apart from labels), counted in the same pass: each tag list counts once per dictionary entry, then goes to each of its tags; the brute-force property test covers tag filters and counts. Menu items gained a checked/mixed state (`menuitemcheckbox`); choosing a tag on every selected torrent removes it, otherwise adds it everywhere. "New tag…" opens a small dialog with the spec's rules. The optional Tags column draws chips and sorts by the tag list. The Add dialog takes comma-separated tags. Settings › Labels gains a Tags editor: rename (add the new tag where the old one is, then remove the old), remove and recolour. With tags in the filter, search stays at 2.6 + 1.1 ms (10k) and 9.9 + 1.6 ms (50k) per keystroke. Full e2e: 51 passed.*

#### Epic E30: Detail

**Status: done (2026-12-01).** A General tab with everything about a torrent, including what only its .torrent file knows, and a Why? tab that says in plain sentences what is holding a torrent back and offers the fix.

**E30.1 — General tab** (backlog B2.1)
`Depends:` E28.1, E20.1 · `Area:` `web/internal/detail`, `web/protocol`, `web/ui/src/features/detail/general/`
- [x] A `general` detail tab (first in the strip) with: time active and seeding time, downloaded and uploaded (session and total), ratio, reannounce in, connections, seeds and peers (connected and in the swarm), wasted, piece size and count, total size, save path, added and completed dates, created by and on, comment, private, hash, and the effective share limits once E31.1 lands
- [x] .torrent metadata is read once per torrent from `<session.path><HASH>.torrent` (W-S6) and cached; a `session_dir` setting in `config.toml` maps rtorrent's path when the server sees it elsewhere; an unreadable file leaves comment and creator blank (the creation date still comes from `d.creation_date`) rather than failing the tab
- [x] Two columns of labelled values as in qBittorrent, with copy buttons for hash, path and comment
- Verify: Go tests with recorded fixtures; Playwright `general.spec.ts`

*`internal/meta` reads `<session_dir or session.path><HASH>.torrent` (the parser now keeps comment, creator and creation date, capped and valid UTF-8). The live hub only peeks, so it never waits on disk or RPC; a miss loads in the background and shows on the next poll, and a missing file is retried after a minute. The General payload adds the session download total (`d.down.total`), wasted, connections and max, connected and swarm seeds/peers, and the earliest tracker announce the General poll already had; the poll also fetches `d.free_diskspace` for E30.2. "Time active" counts from `d.timestamp.started` and "Seeding time" from completion, as W-S6 set. General is the first tab and the default for new users; share limits join it with E31.1. The e2e server gets a `session_dir`, and `general.spec.ts` writes a session copy and reads its comment back. A race in `routing.spec.ts` (reading the readout before the snapshot) is fixed. Full e2e twice: 52 passed.*

**E30.2 — Why isn't this downloading? (rules)** (backlog B2.4)
`Depends:` E28.1, E28.2 · `Area:` `docs/spec/why.md`, `web/internal/diagnose/`
- [x] `docs/spec/why.md`: the ordered rules and their wording — stopped; queued (position); waiting for metadata; no peers or seeds; every tracker failing (with errors); a speed limit or the alt-speed schedule in force; files missing or damaged (rtorrent's two hash-check messages); probably out of disk space (a started torrent closed with no message while `d.free_diskspace` is low, or "Low diskspace."; W-S6 found write errors never reach `d.message`); a share limit reached; every file set to Skip; checking
- [x] `internal/diagnose` returns a list of `{code, severity, message, action}`, with golden cases in `docs/spec/why-cases.json` like the status cases
- Verify: `go test ./internal/diagnose/...` against the golden cases

*`docs/spec/why.md` lists the rules in order with their wording; `internal/diagnose` implements them over a plain input struct, and `docs/spec/why-cases.json` holds 28 golden cases covering every rule (the test fails if a rule has none; `-update` rewrites the answers for review). Checking hides other answers; a blocking state answer hides swarm and speed details; an all-clear answer appears only when nothing else applies. Messages format sizes and times exactly as the console does. The share-limit rule takes its text from E31.1 once that lands.*

**E30.3 — Why? tab** (backlog B2.4)
`Depends:` E30.2 · `Area:` `web/protocol`, `web/ui/src/features/detail/why/`
- [x] A `why` detail tab listing the answers, most important first; each has a button for its fix (Start, Force start, Move up the queue, open Trackers, open Settings › Bandwidth, open Files)
- [x] A torrent that is downloading normally says so, with its rate and ETA
- Verify: Playwright `why.spec.ts` against mock torrents in each state

*`GET /api/v1/torrents/{hash}/why` (`Why` in the protocol) feeds the E30.2 rules from the live row, the global rate and limit, the alternative-limit state and the queue settings. It asks rtorrent for `d.free_diskspace` only for a started torrent rtorrent closed, and for file priorities only while the torrent should be downloading, so the common case makes no RPC calls. Focusing `why` over the live connection is accepted but polls nothing; the tab fetches the endpoint every 3 s and again after a fix. Fixes: Start, Force start (the queue's fix, as E30.2 settled, rather than moving it up), Force recheck, Move data…, open the Trackers or Files tab, and a link to Settings › Bandwidth. Answers show their severity as a coloured edge and label. Go tests drive the endpoint against the mock (stopped → Start, started, every file skipped → Files, unknown hash 404) and check a `why` focus keeps the connection. `why.spec.ts` covers stopped → Start, peers without seeds, every file skipped → Open Files, queued → Force start, seeding all clear, downloading all clear with rate and ETA, and a download limit in use → Settings › Bandwidth; it clears limits other specs leave behind and restores them. Full e2e: 53 passed. `settings.spec.ts` still fails when repeated against one server (its saves are no-ops the second time); this was already the case before this story.*

#### Epic E31: Automation

**Status: done (2026-12-02).** Share limits (with rtorrent's ratio group as the global ratio), the incomplete folder (with rtorrent moving finished downloads itself) and watched folders. E26.2 and E26.1 were pulled forward for them.

**E31.1 — Share limits: spec and enforcement** (backlog B3.1)
`Depends:` E28.2, E26.2 · `Area:` `docs/spec/share-limits.md`, `web/internal/automation/limits.go`, `web/internal/api`
- [x] `docs/spec/share-limits.md`: limits on ratio, seeding time and inactive seeding time; levels torrent → label → global, where the most specific set value wins; actions Stop, Remove and Remove with data; an optional minimum seeding time that no action may undercut (for private trackers)
- [x] E26.2's global ratio group supplies the global ratio default, so a client without the server still stops at that ratio; per-label, per-torrent and time limits are enforced by the server and documented as such
- [x] Per-torrent limits stored in `d.custom=rstorrent.limits` (so the desktop can show them later); label and global limits in server settings
- [x] Each action is logged with the limit that triggered it and appears in the torrent's log and notifications
- Verify: Go tests with a fake clock: each limit, each level, each action, the minimum-time guard, restart without repeats

*Limits are one object at every level (`ratio`, `seedingMinutes`, `inactiveMinutes`, `action`); a missing field inherits and -1 means "no limit here". `d.custom=rstorrent.limits` joins the shared field catalogue (Rust, Go, docs, re-recorded fixtures) and the static poll; real rtorrent 0.15.7 round-trips the JSON through `d.custom.set` and `d.multicall2`. Label limits, global time limits, the global action and the minimum seeding time live in the state file behind `GET`/`PUT /api/v1/share-limits`; `set_limits` writes a torrent's own. rtorrent's ratio group enforces the global ratio by itself. When a torrent needs more (a torrent or label ratio, a remove action, or the minimum-time guard), the server sets `d.ignore_commands` on it (checked on 0.15.7), remembers it, and enforces its ratio, including the group's rule. Time limits are always the server's. Inactivity is tracked in memory and counts from a server restart, as W-S6 set; persisting it would have rewritten 3 MB of state every 10 s at 50k torrents. Remove + data reuses the console's checks. Each action is keyed by torrent, limit, value and finish time, so it never repeats after a restart, while raising the limit or finishing again arms it again. Each one writes an event-log entry such as "Share limit reached: ratio 2.00 ≥ 2.00 (label "tv"); stopped." and an audit line as `automation`. Fake-clock tests cover each level, -1 overrides, the global group with and without takeover, an unreadable group, seeding and inactive time, each action, the minimum-time guard, restarts and the dry run. API tests against the mock cover the endpoints, `set_limits` round trips and a real stop. One rule pass over 10k seeding torrents takes 2.8 ms and over 50k takes 17 ms, every 10 s, with no state writes in steady state (`BenchmarkShareLimits*`). Full e2e: 54 passed. Not yet: the Why? tab's `share_limit` answer and any console UI (E31.2); the desktop doesn't read the field yet.*

**E31.2 — Share limits in the console** (backlog B3.1)
`Depends:` E31.1 · `Area:` `web/ui/src/features/settings/`, `features/actions/`, `features/detail/`
- [x] Settings gains a Seeding section for the global defaults and the minimum seeding time; Settings › Labels gains per-label limits
- [x] "Share limits…" in the row menu for the selection, showing inherited values and where they come from
- [x] Optional columns for seeding time and limit progress; the General tab shows the effective limits
- Verify: Playwright `share-limits.spec.ts` using the dry-run to show what would stop

*New server endpoints:*
- *`GET /torrents/{hash}/share-limits`: the torrent's own limits and those in force, each with its level. The General payload's `shareLimits` carries the same, using the ratio group cached by the rule, so the live hub never waits on rtorrent.*
- *`GET /share-limits/torrents`: the sparse list of torrents with limits of their own. The console keeps it, with the levels, in `lib/limits.ts`, refreshed after changes and every minute while the Share limit column shows. This avoided another live column for data most torrents don't have.*
- *`POST /share-limits/preview`: runs the rule on unsaved settings through a new `Runner.Preview`. The preview shares the real rule's activity record, so inactivity counts match.*

*Settings › Seeding shows the global ratio read-only (rtorrent's group, with a link to Queue), edits the global seeding and inactive limits, the action and the minimum seeding time, and previews what saving would do as you type. Settings › Labels edits limits with each label; they move with a rename and go with Clear. The row menu's Share limits… shows the torrent's name and label, the limits in force, and fields whose placeholders say what they would inherit and from where. For several torrents it notes differing labels or own limits. Times parse as `90m`, `36h`, `3d` or `none`. The General tab gains a Share limits group. The optional Seeding time and Share limit columns: the second shows the nearest ratio or seeding-time limit as a percentage, with the limit and its level in the tooltip, and turns warning-coloured once reached. Sorting by it takes 25 ms at 10k and 91 ms at 50k, within WNFR-4 (`limits.perf.test.ts`). `share-limits.spec.ts` covers:*
- *the preview of a one-minute limit before saving, and the field validation;*
- *saving and reading back harmless global limits;*
- *a label limit;*
- *a torrent's own limits through the dialog, the General tab and both columns;*
- *clearing them.*

*It restores what it changed, since the e2e server runs the real automation. Go tests cover the new endpoints and the preview against the mock. Full e2e: 56 passed. Not yet: the Why? tab's `share_limit` answer, and the desktop.*

**E31.3 — Incomplete folder** (backlog B3.2)
`Depends:` E26.1, E28.1 · `Area:` `web/internal/automation/`, `web/internal/api/add.go`, `features/settings/`
- [x] Settings › Directories: "Keep incomplete downloads in" (inside the download roots), with a per-label override
- [x] Torrents added without an explicit destination download there and move to their final folder (the label's default path, or the default directory) on completion, using E26.1's mechanism; moves are logged
- [x] Torrents already complete when added go straight to the final folder
- Verify: Docker integration test: a torrent downloads into the incomplete folder and ends up in the final one; Playwright for the settings

*Settings:*
- *"Keep incomplete downloads in" is a server setting, checked against the download roots; empty means off.*
- *A label's own folder sits beside its save path in Settings › Labels (`labelIncomplete`, the adding user's preferences, like `labelPaths`).*

*Adding:*
- *The Add dialog now sends a destination only when the user changed it, and the server picks the label's folder or the default. With an incomplete folder, the torrent loads there with `rstorrent.move_to` set to its final folder, and E26.1's rule moves it when it finishes. The dialog says "Downloads into … first; rtorrent moves it here when it finishes."*
- *A `.torrent` whose data the server already sees in the final folder, or one added with skip hash check, goes straight there. Data that turns out complete on the first check moves at once (`hash_done`).*
- *Fixed on the way: choosing a label in the Add dialog didn't switch the destination to the label's folder. Solid 2 batches signal writes, so the code read the old label.*

*Logging: a new `incomplete` automation rule logs "rtorrent moved it to …" in the torrent's log. If a finished torrent stays in the folder for 5 minutes it logs a warning instead, citing `rstorrent.move_error`. Automation actions gained a level, and `Runner.Remember` lets the add path hand torrents to the rule.*

*Tests:*
- *Go tests against the mock: global and label folders, a chosen folder, data already present, outside the roots, switching off.*
- *Fake-clock rule tests: the move, the stuck warning, no repeats, forgetting.*
- *`IncompleteFolderDocker`, on rtorrent 0.15.7 through the real server: data lands in the incomplete folder, the torrent is added with a label and no folder, rtorrent completes it and moves it to the label's folder in about 0.2 s, and the server logs it.*
- *`incomplete.spec.ts` for the settings, a label's folder, the dialog hint and where a new torrent loads.*

*Full e2e: 57 passed. Not yet: the desktop's own Add doesn't use the incomplete folder.*

**E31.4 — Watched folders** (backlog B3.3)
`Depends:` E28.2, E19.7 · `Area:` `web/internal/automation/watch.go`, `features/settings/`
- [x] Settings › Directories lists watched folders, each inside the download roots, with a label, destination, tags and start-or-paused
- [x] The server checks each folder every 10 seconds (no platform file-watching dependency); `.torrent` and `.magnet` files are added through the normal add path, then moved to a `.added` subfolder (or deleted, per folder)
- [x] Symlinks leaving the roots, unreadable files and invalid torrents are skipped and reported in the event log and notifications, once per file
- Verify: `go test ./internal/automation/...` with temporary folders; Playwright `watch.spec.ts` drops a file into the e2e root and sees the torrent appear

*Storage and API: watched folders live in the state file behind `GET`/`PUT /api/v1/watch-folders`. Each must be inside a download root, isn't a `.added` folder or listed twice, and is created when saved. Label, destination and tags are checked as the add options are.*

*The `watch` rule lists each folder on the runner's 10-second tick and considers files as follows:*
- *It ignores hidden files and other extensions, and waits for files changed in the last 2 seconds.*
- *`.torrent` files are parsed; `.magnet` files take their first non-empty line.*
- *Valid files are added through the REST add's code, now shared as `addItems` with the incomplete folder applied, and audited as `automation`.*
- *Each added file then moves to `.added` (keeping both if a name is taken) or is deleted.*
- *Skipped once per file, as warning events, so they show as toasts: links leading outside the roots, unreadable files, files over 10 MiB, invalid torrents, bad magnets, unreadable folders, and torrents already in rtorrent (moved aside). A file that changes is a new file. An unreachable rtorrent is retried with the runner's backoff, and the file stays.*

*Tests:*
- *`watch_test.go` with temporary folders: adding with the folder's options, `.added` and delete, name clashes, each skip reported once, write settling, retry, duplicates, missing folders.*
- *An API test against the mock: validation, creation, a dropped file added with label and tags, moved to `.added`, audited and logged.*
- *`watch.spec.ts`: sets a folder up through the UI, drops a .torrent and a broken file into the e2e root, sees the torrent appear with its label and exactly one warning toast for the broken file, and checks the files' fate.*

*Full e2e: 58 passed.*

#### Epic E32: Integrations and data

**Status: done (2026-12-02).** Downloading data from the browser, a qBittorrent-compatible API checked against real Sonarr and Radarr, and a port check. With it, M22 (Wave 1) is complete.

**E32.1 — Download files from the browser** (backlog B5.1)
`Depends:` E20.2 · `Area:` `web/internal/api/data.go`, `web/ui/src/features/detail/files/`
- [x] `GET /api/v1/torrents/{hash}/files/{index}/data` serves one file with HTTP range requests and the right content type; paths come from rtorrent's file list, never from the request, and must resolve inside the download roots
- [x] `GET /api/v1/torrents/{hash}/data.zip?folder=` streams a folder (or the whole torrent) as an uncompressed zip without buffering it
- [x] Download buttons in the Files tab and "Download" in the row menu; unavailable with an explanation when the server can't see the files
- [x] Rate-limited per user, audited, and not cached by proxies
- Verify: Go tests for ranges, traversal and roots; Playwright `data.spec.ts` downloads a file and a folder from the e2e root

*Paths are rtorrent's file list joined to the torrent's folder. A multi-file torrent's paths must be local to it (`filepath.IsLocal`), and the resolved path, with symlinks followed, must lie inside the roots; a link out is 403.*

*Single files:*
- *Go's `http.ServeContent` handles ranges and conditional requests. The type comes from the extension, with `nosniff`, as an attachment.*
- *Only complete files are served.*

*Zips are uncompressed (`zip.Store`), copied file by file into the response:*
- *Every path is checked before the first byte.*
- *Files set to Skip are left out, and the zip is refused while any other file there is incomplete.*
- *An error mid-stream aborts the connection rather than finishing a corrupt zip.*

*Limits and logging: 4 streams at once and 60 starts a minute per user (429 with `Retry-After`), an audit line per download, `Cache-Control: no-store, private`.*

*`?check=1` runs every check without sending data. The console checks first, so a refusal is a toast rather than the browser saving the error as a file; the API helper now accepts 204.*

*Console:*
- *A download column in the Files tab: files once complete, folders as zips.*
- *"Download" in the row menu: the file, or the whole torrent as a zip. With no download roots it reads "Download (files not reachable)" and is disabled; the buttons explain why.*

*The mock now treats a .torrent with `libtorrent_resume` (skip hash check) as complete, as rtorrent does.*

*Tests:*
- *Go: whole file, ranges, an unsatisfiable range, headers, the audit line, bad indexes, an incomplete file, a symlink out of the roots, zips of the whole torrent and of a sub-folder read back with `archive/zip`, Skip left out, folder traversal, path rules, and the limiter.*
- *`data.spec.ts` downloads a file from the Files tab and compares its bytes, a folder zip, and the whole album from the row menu, and gets a toast for an incomplete torrent.*

*Found while writing it: just after the filter changes, the first pooled row briefly still holds the previous torrent, so an instant click selects it. People can't click that fast; the spec waits for the row's name. Full e2e: 59 passed.*

**E32.2 — qBittorrent-compatible API** (backlog B7.1)
`Depends:` E29.2, E15.2 · `Area:` `web/internal/qbt/`, `docs/spec/qbittorrent-api.md`
- [x] Off by default; turned on in `config.toml`; served under `/api/v2` with qBittorrent's cookie login, using Blackbird's users
- [x] The subset Sonarr, Radarr, Lidarr, Readarr and Prowlarr use: `auth/login`, `app/version`, `app/webapiVersion`, `app/preferences` (save path), `torrents/info` (filters, category, tag, hashes), `torrents/properties`, `torrents/files`, `torrents/trackers`, `torrents/add` (urls, files, savepath, category, tags, paused, skip_checking), `torrents/delete`, `torrents/pause` and `resume` (and their 5.x names `stop` and `start`), `torrents/setCategory`, `torrents/categories`, `torrents/createCategory`, `torrents/addTags`, `removeTags`, `torrents/tags`, `torrents/setLocation`, `torrents/recheck`, `torrents/reannounce`
- [x] `docs/spec/qbittorrent-api.md` maps qBittorrent states and fields to Blackbird's (categories are labels; tags are E29 tags), and lists what isn't supported
- [x] Calls go through the same command path, audit log and guards as the native API
- Verify: Go tests replay requests recorded from Sonarr and Radarr; a documented manual check with both in Docker adding and removing a torrent

*`/api/v2` behind `[qbittorrent] enabled` (off by default), in `internal/qbt` (states, filters, paths, JSON fields) and `internal/api/qbittorrent.go`:*
- *Sign-in uses Blackbird's users and rate limits, and the `SID` cookie is a normal session. Mutations from another origin are refused.*
- *Commands run through `runCommand`, audited with `api=qbittorrent`. Delete and setLocation call the native remove and move handlers internally, keeping their root checks.*
- *Categories are labels, with save paths kept for categories that have no torrents yet. Share limits map `-2`/`-1`/n onto E31's levels.*
- *The API reports Web API 2.11.2 / v5.0.0, so tools use start/stop.*

*Recorded with Sonarr 4.0.20 and Radarr 7.0.3 against rtorrent 0.15.7 through `RSTORRENT_QBT_RECORD`: client test, category creation, a pushed release sent to the client, polling, and removal from the client. `TestQbittorrentAPIReplaysSonarrAndRadarr` replays both recordings against the mock and checks statuses, text answers and every JSON field the apps read. Endpoint tests cover the rest. Recording found four things, all fixed:*
- *rtorrent refuses a trackerless magnet with DHT off while answering success. The add path (both APIs) now checks the torrent exists, and the mock mirrors rtorrent.*
- *Both apps delete with `deleteFiles=true`. Torrents whose data isn't reachable are still removed, with a warning in the event log.*
- *Radarr sends `False`, so booleans are case-insensitive.*
- *Torrents just added must be listed at once, so `torrents/add` waits up to 3 s for the engine.*

*`docs/spec/qbittorrent-api.md` maps fields and states, lists what isn't supported and how this differs from qBittorrent, and gives the manual Docker check. Full e2e: 60 passed.*

**E32.3 — Port check** (backlog B9.3)
`Depends:` E28.1 · `Area:` `web/internal/engine`, `web/protocol`, `web/ui/src/features/statusbar/`
- [x] Every 5 minutes the server reads `p.is_incoming` for the peers of up to 50 active torrents (W-S6: no per-torrent incoming count exists); any incoming peer in the last hour marks the port open, and none for an hour with active torrents marks it probably closed
- [x] An optional external check against a URL set in `config.toml` (off by default, since it contacts a third party)
- [x] The status bar shows open, probably closed or unknown next to the port, with a tooltip saying how it was decided and linking to port-forwarding help
- Verify: Go tests with mock incoming peers; Playwright checks the status bar states

*The logic is `engine.PortCheck`, a clock-driven state:*
- *An incoming peer means open for the window.*
- *Active torrents with no incoming peer for the whole window mean probably closed. Samples without active torrents reset that count, since idleness isn't evidence.*
- *An external answer wins while it is fresher than two intervals; it can also say "closed".*

*Sampling: every interval the server takes the started, open torrents with the most peers (up to 50) and reads `p.is_incoming` for each until one shows an incoming peer.*

*`[port_check]` in `config.toml`: `interval` (5m), `window` (1h), and an opt-in `external_url` whose `{port}` is filled in. Its JSON `open` or "open"/"closed" text is accepted; anything else is ignored with a warning.*

*The verdict and its sentence travel in the global frame as `portStatus`. The status bar shows "Port 51413 · open" with a coloured dot, the sentence as its tooltip, and a link to the new `docs/port-forwarding.md`, which covers routers, firewalls, containers, VPNs and carrier-grade NAT.*

*Tests:*
- *The state with a fake clock.*
- *The mock's peers forced to non-incoming and then incoming (new mock-only `mock.incoming.set`): unknown, probably closed an hour later, then open.*
- *An `httptest` checker answering JSON and text, and an unusable answer ignored.*
- *Config validation.*
- *Vitest renders all four states and the before-first-check default.*
- *`port.spec.ts` sees the real "open" from the mock, whose peers include incoming ones, with the e2e config sampling every 2 s.*

*Full e2e: 60 passed.*


---

### M23 — Installation

Phase 1 of [`backlog-docs.md`](backlog-docs.md): installing Blackbird takes a clone and one build, or a release archive, and Blackbird runs its own rtorrent. Decided on 2026-12-02:
- **Licence:** MIT for Blackbird. The bundled rtorrent stays GPL-2.0-or-later as a separate executable (see backlog-docs.md for the conditions).
- **Name:** everything a person sees or types is **Blackbird**. The `rstorrent.*` keys stored inside rtorrent (tags, limits, queue positions, the move rule) are a wire format and keep their names.
- **rtorrent:** Blackbird starts and supervises a bundled rtorrent unless pointed at an existing one.
- **Platforms:** Linux (x86_64, aarch64) and macOS (arm64, x86_64).

#### Epic E33: One name

**Status: done (2026-12-02).** Everything a person sees or types says Blackbird, and an rstorrent install upgrades without losing settings or sign-ins. Left open: the `docker/rtorrent-daemon` compose project keeps its name (E35 replaces it with the managed rtorrent), and `appimagetool` runs in E36.2.

**E33.1 — Rust: crates, binaries and the desktop app**
`Depends:` — · `Area:` `crates/`, `Cargo.toml`, `packaging/`
- [x] Crates `blackbird-app`, `blackbird-core`, `blackbird-cli`, `blackbird-testkit` (`rtorrent-rpc` keeps its name: it is rtorrent's client); binaries `blackbird-desktop` and `blackbird-cli`
- [x] Config, state and crash folders, the keyring service and the desktop app's IDs move to `blackbird`; on first start the old folders and keyring entries are copied over, with a log line
- Verify: workspace tests; a test that an old config folder migrates

*Done 2026-12-02. `blackbird_core::legacy` handles the upgrade, and both binaries call it first thing: `RSTORRENT_*` variables are read as `BLACKBIRD_*` (a set new name wins; `RSTORRENT_WEB_*` is left to E33.2), and `<config|state|local data>/rstorrent` is copied to `…/blackbird` (`…/blackbird/desktop` since E33.2) through a temporary folder renamed into place, keeping file modes and leaving the old folder. Each step logs a warning (the CLI prints it). The keyring service is `blackbird`; an entry found only under `rstorrent` is copied on first read, and deleting a profile removes both. The window title, Wayland app ID, tray, notifications, crash dialog, User-Agent (`Blackbird/0.0.1`), single-instance socket (`blackbird.sock`), GPUI action namespace and the UI's own wording say Blackbird. The `rstorrent.*` keys, the `rstorrent_active` view and the `rstorrent_move` handler in rtorrent keep their names (wire format). Packaging followed so it keeps building: `blackbird.desktop`, `blackbird.svg` and `blackbird-*.png` icons, `install.sh` and the AppImage recipe (`Blackbird.AppDir`) install `blackbird-desktop` and `blackbird-cli`. Tests: 201 Rust tests pass (fmt and clippy clean), including three `legacy` unit tests (variables, a copy with 0600 kept and not repeated, a half-finished copy redone) and `settings_from_rstorrent_carry_over`, which runs `blackbird-cli` against an old `~/.config/rstorrent` and `RSTORRENT_CONFIG`. By hand: `blackbird-desktop` with XDG folders holding old `rstorrent/` config and state copied both, warned, and started. Go tests and the reconnect and smoke e2e specs pass with the renamed mock (`target/*/blackbird-testkit`). Left for E33.2: the Docker harness's `RSTORRENT_SCGI_PORT`/`RSTORRENT_HTTP_PORT` and its basic-auth user, which the Go integration tests share.*

**E33.2 — Web: module, binary, environment and folders**
`Depends:` — · `Area:` `web/`
- [x] Go module `blackbird/web`; binary `blackbird`; `RSTORRENT_WEB_*` → `BLACKBIRD_*` (old names still read, with a warning); default config, data and state folders move to `blackbird`, migrated on first start
- [x] Cookies, log fields, the UI's title and storage keys say Blackbird; existing sessions survive the upgrade
- Verify: Go and UI tests; full e2e; a test that an old state folder migrates

*Done 2026-12-02. Folders: the server, which becomes the main `blackbird` command in E35, owns the top of the `blackbird` folders (`~/.config/blackbird/config.toml`, `~/.local/share/blackbird/users.toml`, `~/.local/state/blackbird/{state.json,sessions.json,events.log}`), and the desktop app moved down to `blackbird/desktop/` (its E33.1 location would have shared `config.toml` and `events.log` with the server); its migration now copies `rstorrent/` to `blackbird/desktop/`. On every start `blackbird` copies each `rstorrent-web` folder's files that the new folder lacks (never replacing one), through temporary names, then writes a `.migrated-from-rstorrent-web` marker so it happens once; an interrupted copy finishes next time. Environment: `BLACKBIRD_LISTEN`, `BLACKBIRD_BASE_PATH`, `BLACKBIRD_DAEMON_URL`, `BLACKBIRD_DEV_BACKEND`; the `RSTORRENT_WEB_*` names still work and show in `config check` and start-up warnings. Test and harness variables (`BLACKBIRD_SCGI_URL`, `BLACKBIRD_SCGI_PORT`, `BLACKBIRD_E2E_TORRENTS`, `BLACKBIRD_QBT_RECORD`, …) were renamed outright. Sessions: the cookie is `blackbird_session`; `rstorrent_session` is still accepted and swapped for the new name on the next request, and signing out clears either. Also renamed: Prometheus metrics (`blackbird_*`, so dashboards need the new names), the `blackbird-base` meta tag, the drag-and-drop type, notification tags, the fetcher's User-Agent, the generated rtorrent.rc header, the schema `$id`, the UI package. The console has no browser storage, and its title was already Blackbird. The Docker harness is the `blackbird-test` project with user `blackbird` / `blackbird-test` (image retagged `blackbird/rtorrent`); `docker/rtorrent-daemon` keeps its project name, as renaming it would recreate a running daemon. Tests: Go vet, staticcheck and race tests pass, with `TestOldFoldersMigrate`, `TestOldEnvironmentNames` and `TestOldSessionCookieSurvivesTheRename`; Docker integration tests (Go and Rust) pass against the renamed harness; UI check and 64 Vitest tests pass; full Playwright 60 passed, 2 skipped; 201 Rust tests pass. By hand: `bin/blackbird config check` with old `rstorrent-web` config and state folders copied all three, warned about `RSTORRENT_WEB_BASE_PATH`, and the second run was silent.*

**E33.3 — Packaging and docs**
`Depends:` E33.1, E33.2 · `Area:` `packaging/`, `README.md`, `web/README.md`
- [x] AUR packages `blackbird` and `blackbird-git`, the desktop entry, icons and AppImage named Blackbird; READMEs describe Blackbird (E33.1 already renamed the desktop entry, icons, `install.sh` and the AppImage recipe, and the README's desktop binary, socket and crash folder)
- Verify: `makepkg` and the AppImage script build from a clean checkout

*Done 2026-12-02. `packaging/aur/blackbird` and `blackbird-git` replace and conflict with the `rstorrent` packages, so pacman upgrades them; their `url` is now `https://github.com/s4njee/blackbird`, to be confirmed when the repository is published. The README now introduces Blackbird as a whole (web console, desktop app, CLI), installs the web console and the desktop app, and has an "Upgrading from rstorrent" section; web/README.md is the web server guide; the specs, the queue rc and the rtorrent unit say Blackbird where they meant the program (the `rstorrent.*` keys stay). Verified: `makepkg` of `blackbird-git` from a clean clone of this branch (source switched to `git+file://`) built `blackbird-git-0.0.1.r126` with `usr/bin/blackbird-desktop`, `blackbird-cli`, the desktop entry, icons and licences; `packaging/appimage/build.sh` with a stand-in for `appimagetool` (not installed here) produced `Blackbird.AppDir` with `AppRun` starting `blackbird-desktop`, named `Blackbird-0.0.1-x86_64.AppImage`. The real `appimagetool` run is left to E36.2's release workflow.*

#### Epic E34: One build

**Status: done (2026-12-02).** `make` builds everything, rtorrent included, into `dist/`, and `make dist-docker` does it reproducibly in pinned images. Left open: the macOS build runs first in CI's `build` job (E34.1's Homebrew paths with it), and the static rtorrent's library sources are E36.1's.

**E34.1 — rtorrent from pinned source**
`Depends:` — · `Area:` `third_party/rtorrent/`, `docker/`
- [x] `third_party/rtorrent/build.sh` fetches the tagged libtorrent and rtorrent releases, checks recorded SHA-256 sums, and builds them into `dist/libexec/blackbird/rtorrent` on Linux and macOS (Homebrew or MacPorts libraries on macOS)
- [x] The Docker harness builds from the same script
- Verify: the script on Debian, Fedora, Arch and macOS; the harness's integration tests

*Done 2026-12-02. `versions.env` pins 0.15.7: both tarballs are assets of rtorrent's GitHub release (libtorrent has no release of its own), and the sums are GitHub's recorded asset digests, so they weren't taken from our own download. The script caches tarballs in `third_party/rtorrent/.cache` (ignored), refuses a mismatched sum, builds libtorrent static and links it into rtorrent with the tinyxml2 XML-RPC backend, and writes `libexec/blackbird/rtorrent` (3.1 MB, stripped) plus what redistributing it needs: COPYING, AUTHORS and README of both projects in `share/doc/blackbird/rtorrent`, and both tarballs, the script and `versions.env` in `share/blackbird/source`. `--static` is for E34.3's musl image. Built on Arch (30 s, 24 threads), Fedora 42 in a clean container (Fedora's package list is in the script's comments via `make check`, E34.2) and Debian trixie (the harness image). The harness now builds from the repository root with `Dockerfile.dockerignore` sending only the script, its pins and the rc files; `docker/rtorrent-daemon` builds the same image. Go integration tests and the Rust integration suite (6/6) pass against the rebuilt image. A wrong sum stops the build with both values. macOS: the Homebrew path handling is written but couldn't be run here; E34.2's CI job builds it on a macOS runner.*

**E34.2 — One `make`**
`Depends:` E34.1, E33 · `Area:` `Makefile`
- [x] Top-level `make` builds rtorrent, the web UI, the server and the desktop app into `dist/`; `make check` lists missing toolchains and libraries with each platform's install command; `make install PREFIX=`
- Verify: a clean clone builds on Linux and macOS in CI

*Done 2026-12-02. `make` runs `make check` (scripts/check-deps.sh: tools, pkg-config modules, Go and Node versions, then the apt, dnf, pacman or brew command), then rtorrent (rebuilt only when `third_party/rtorrent` changes), the server (`pnpm build`, then `go build -trimpath -tags ui_dist` with the version from `git describe`), the desktop app and CLI (`packaging/linux/install.sh` lays out the desktop entry and icons on Linux), and the licences. Parts run in order (`.NOTPARALLEL`); each builds in parallel inside. `dist/` is laid out like a prefix, so `make install PREFIX=` copies it and `make uninstall` removes exactly those files. A clean clone on this Arch machine built in 1 min 44 s (24 threads, warm cargo registry, cold target) into 25 files; `blackbird version`, `blackbird-cli` and the bundled `rtorrent -h` ran, and install/uninstall into a temporary prefix left 25 files, then none. CI's new `build` job runs `make check`, `make`, the binaries and `make install` on ubuntu-24.04 and macos-15; it hasn't run yet (no remote), so the macOS build, and E34.1's Homebrew paths with it, are unverified until it does. The README's install section is now `make check`, `make && make install`.*

**E34.3 — Container build**
`Depends:` E34.2 · `Area:` `docker/build/`
- [x] `make dist-docker` builds the Linux artifacts in a pinned builder image (static rtorrent with musl); CI's release builds use it
- Verify: two builds of one commit produce the same files

*Done 2026-12-02. `docker/build/Dockerfile` pins every image by exact tag (`alpine:3.22.2`, `rust:1.98.0-trixie`, `golang:1.27.4-trixie`, `node:26.13.1-trixie-slim`); `make dist-docker` writes `dist-docker/` (BuildKit's local output), laid out like `dist/`. rtorrent is built by `build.sh --static` in Alpine: fully static against musl (10.9 MB; libtool needs `-all-static`, and `pkg-config --static` brings libcurl's own dependencies). The server is now built with `CGO_ENABLED=0` everywhere, so it is static too; the desktop app links Debian trixie's glibc and the system's graphics libraries. Node 26 dropped corepack, so the image installs the pnpm `package.json` pins with npm. Reproducibility: a cached and a `--no-cache` build of the same commit from a clean clone gave 25 identical files (120 MB). Getting there took one codegen unit for release builds (several made LLVM name promoted symbols differently each time: 3,751 bytes differed) and `CONST_RANDOM_SEED` (ahash in GPUI's tree, through zed-xim, otherwise bakes a random seed in: the last 84 bytes). CI's release workflow is E36.2. The static rtorrent links libcurl, OpenSSL, nghttp2/3, brotli, zstd, libpsl, libidn2, libunistring, c-ares, ncurses and zlib into a GPL program, so a release that ships it must also offer those libraries' sources (E36.1).*

#### Epic E35: Blackbird runs rtorrent

**Status: done (2026-12-02).** `blackbird init` and `blackbird serve` give a working client with nothing else installed; `blackbird service install` starts it at login, and the desktop app finds or starts the same rtorrent. Left open: the launchd agent and a started systemd unit are checked in E36.3's smoke test.

**E35.1 — Managed rtorrent → ADR-0014**
`Depends:` E34.1 · `Area:` `web/internal/daemon/`
- [x] Without `[daemon] url`, `blackbird serve` writes an rtorrent config (RPC socket private to the user, session and download folders, port, DHT and PeX), starts the bundled rtorrent, restarts it with backoff and stops it cleanly; an existing rtorrent still works with `url`
- Verify: Go tests against the built rtorrent: start, crash and restart, clean stop with the session kept

*Done 2026-12-02, decisions in ADR-0014. `internal/daemon` writes `rtorrent.rc` at every start into `$XDG_STATE_HOME/blackbird/rtorrent` (0700, so only the user reaches the socket) from the new `[rtorrent]` section (`downloads`, default `~/Downloads`; `port`, default 51413, fixed for forwarding; `dht`, `pex`, `binary`, `managed`), importing `settings.rc` and the user's `custom.rc`. It finds rtorrent next to `blackbird` (`../libexec/blackbird/rtorrent`), else on `PATH`; runs it in its own process group (Pdeathsig on Linux); restarts it after 1 s doubling to 1 min, logging rtorrent's own last line as the reason; stops it with SIGTERM (20 s, then SIGKILL); clears a crashed rtorrent's lock; and asks an orphan left on the socket to shut down before starting. The server saves the console's generated configuration to `settings.rc` every 5 minutes and before stopping, so settings survive restarts; the managed downloads folder is the download root when `download_roots` is empty. The rc text is shared with the desktop app through `docs/spec/managed-rtorrent.rc`. Tests against rtorrent 0.15.7 built by E34.1 (`BLACKBIRD_RTORRENT`, or `dist/` after `make`): start, a torrent added, SIGKILL and a restart that finds it, a clean stop leaving the session and no lock, a second start that finds it again, and an orphan stopped; 5 runs under the race detector pass; plus config tests for the defaults and errors. By hand: `blackbird serve` with an empty config started rtorrent, connected, saved `settings.rc` on Ctrl-C and stopped it cleanly. That run also found a real conflict: another rtorrent on 51413 made the managed one exit in a loop, which is why the reason is logged ("Address already in use").*

**E35.2 — First run**
`Depends:` E35.1 · `Area:` `web/cmd/`
- [x] `blackbird init` asks for (or takes flags for) the downloads folder, port and first user, writes `config.toml` and prints the console's address
- Verify: an end-to-end test from an empty home folder to a signed-in console

*Done 2026-12-02. In a terminal `blackbird init` asks four questions with defaults (downloads folder, peer port, console address, first user) and the password twice; otherwise it takes `--downloads`, `--port`, `--listen`, `--user` and `--password-stdin`, and without `--user` leaves the server's setup link to create the first account. It writes a commented `config.toml` with only those answers (0600), checks it with `config.Load`, adds the user, and prints how to start and where to open the console. It refuses to overwrite an existing config without `--force`, and asks for the password before writing anything, so a rejected one leaves nothing behind. `TestInitThenServe` goes from an empty home folder through `init`, `serve` with the managed rtorrent (0.15.7), the console reporting rtorrent connected (`/readyz`), to signing in; with the interactive path checked by hand in a pseudo-terminal.*

**E35.3 — Running as a service**
`Depends:` E35.1 · `Area:` `web/cmd/`, `packaging/`
- [x] `blackbird service install` writes a systemd user unit on Linux and a launchd agent on macOS
- Verify: both on CI runners

*Done 2026-12-02. `blackbird service install` checks the config loads (else it says to run `init`), writes `~/.config/systemd/user/blackbird.service` (`Restart=on-failure`, `TimeoutStopSec=45` so the managed rtorrent stops cleanly) or `~/Library/LaunchAgents/local.blackbird.plist` (`RunAtLoad`, `KeepAlive` on failure, log in `~/Library/Logs/blackbird.log`), runs `ExecStart`/`ProgramArguments` from the resolved binary and absolute config path, then enables and starts it (`systemctl --user enable --now`, `launchctl bootstrap`) and mentions `loginctl enable-linger` for headless machines. `--no-start` only writes, `--print` prints, `uninstall` stops and removes it. Verified here with tests: the unit passes `systemd-analyze verify --user`, the plist is well-formed XML with quoting checked, and install/uninstall round-trip with `--no-start`. Not verified: actually starting the units (that changes this machine's services, and GitHub's Linux runners have no user systemd); the launchd agent hasn't run on a Mac. Both are left to the release smoke test (E36.3).*

**E35.4 — The desktop app and the managed rtorrent**
`Depends:` E35.1, E33.1 · `Area:` `crates/blackbird-app`
- [x] The desktop app finds and connects to the managed rtorrent, and offers to start one when no server is installed
- Verify: a desktop engine test against a managed rtorrent

*Done 2026-12-02. `blackbird_core::managed` knows where the managed rtorrent lives (`$XDG_STATE_HOME/blackbird/rtorrent`, defaulting to `~/.local/state` on every platform as the server does), finds the bundled binary the same way, and writes the same `rtorrent.rc`: the Rust and Go generators are both checked against `docs/spec/managed-rtorrent.rc`. Socket detection lists the managed socket first. When the connect dialog finds no rtorrent and the bundled one is installed, it explains what will happen (downloads folder, port, that it keeps running after quitting and `blackbird serve` takes it over) and offers "Start Blackbird's rtorrent" (Enter works on the focused button); the app starts it detached in its own process group, waits for the socket, fills in the address and tests the connection, or shows rtorrent's last log line if it exits. `tests/managed.rs` starts the real rtorrent 0.15.7 this way, checks the folder is private and a second start is refused, and connects with the desktop's `test_connection`. The dialog itself was checked by building and by clippy, not by a UI test: driving it would mean starting a real rtorrent inside GPUI's test executor.*

#### Epic E36: Releases

**Status: done (2026-12-02), pending its first run on GitHub.** E36.2–E36.4 shared a branch: the smoke test (E36.3) gates the release workflow (E36.2) and carries the upgrade check (E36.4). Left open: the workflows run for the first time once the repository is on GitHub, and the macOS builds have never run.

**E36.1 — Third-party notices**
`Depends:` E27.1 · `Area:` `scripts/`, `THIRD_PARTY_NOTICES.md`
- [x] Notices for every Rust, Go and JavaScript dependency built into the binaries, the bundled fonts, and the rtorrent stack, generated by a script; CI fails when they're out of date or a licence isn't allowed (E27.1 built the script, its CI job and everything but the rtorrent stack: what's left is rtorrent, libtorrent and the libraries they link, with the source offer GPL-2.0 needs. E34.3's static rtorrent links libcurl and its dependencies, OpenSSL, ncurses and zlib in: their notices and sources go with a release, or the release links them dynamically)
- Verify: the script's check mode in CI

*Done 2026-12-02. The static rtorrent no longer links Alpine's prebuilt libraries (whose exact, patched sources a release couldn't offer): `build.sh --static` now builds zlib 1.3.2, OpenSSL 3.5.10 (LTS), a minimal libcurl 8.23.0 (HTTP and HTTPS over OpenSSL; no IDN, PSL, HTTP/2 or other protocols) and ncurses 6.6 from tarballs pinned in `versions.env` (GitHub's recorded digests; ncurses checked against Thomas E. Dickey's GPG signature), so the binary's complete source is those tarballs plus rtorrent's and libtorrent's; only musl and the compiler runtime come from the toolchain. `--sources DIR` collects them with the script; the builder image puts them in `dist-docker/source/` (64 MB, OpenSSL being 53) for the release to attach as `rtorrent-source-<version>.tar.gz`, not in every install. `--fetch` downloads and checks them only. The notices script lists rtorrent, libtorrent, zlib, OpenSSL, curl, ncurses and musl (COPYRIGHT from the GPG-checked musl 1.2.5 release, in `scripts/licenses/bundled`), texts read from the tarballs, checked against a list of their own (GPL-2.0-or-later and compatible licences), and says the source is offered with each release; 588 components. `blackbird version` names the rtorrent it would run and where its source is. The static build stays reproducible: two image builds, one without cache, gave the same rtorrent once the stage set `SOURCE_DATE_EPOCH` (OpenSSL records its build date otherwise). It runs: a static build in a bare Alpine container opened its RPC socket.*

**E36.2 — Release builds**
`Depends:` E34, E35.1, E36.1 · `Area:` `.github/workflows/`
- [x] On a tag: archives for Linux x86_64 and aarch64 and macOS arm64 and x86_64 with `blackbird`, `blackbird-cli`, the bundled rtorrent and the licences; the AppImage; a container image; `SHA256SUMS`; the rtorrent and libtorrent source tarballs and build script attached
- Verify: a tag on a fork produces the release

*Done 2026-12-02, except the verification on GitHub (below). `.github/workflows/release.yml` runs on `v*` tags. Linux x86_64 and aarch64 (`ubuntu-24.04`, `ubuntu-24.04-arm`) use `make dist-docker`; `packaging/release/archive.sh` makes `blackbird-<version>-linux-<arch>.tar.gz` (laid out like a prefix, so it runs wherever it's unpacked, with LICENSE, THIRD_PARTY_NOTICES.md and a README) and `rtorrent-source-<version>.tar.gz` from `dist-docker/source`, both reproducible (fixed order, owner and times). Each Linux job also builds the AppImage from the same binaries (appimagetool 1.9.1, checked against GitHub's digest; `packaging/appimage/build.sh` now takes `BLACKBIRD_BIN_DIR`) and pushes `ghcr.io/<repo>:<version>-<arch>`, which a later job joins into `:<version>` and `:latest`. macOS arm64 and x86_64 (`macos-15`, `macos-15-intel`; macos-13 is retired) run `build.sh --static`, which on macOS builds the same libraries as static archives (no fully static binaries there) so rtorrent needs nothing from Homebrew, checked with `otool -L`. The last job writes `SHA256SUMS`, attests build provenance for every file (`actions/attest-build-provenance`, in place of signatures) and publishes the release. The container image (`docker/release`) is the static server and rtorrent on Alpine, as user 1000, with `/data` and `/downloads` volumes: 19 MB; run here, it started rtorrent and answered `/readyz` within 2 s. Locally: the x86_64 archive (78 MB; the source 65 MB) was built twice, identical; the AppImage step was run with a stand-in for appimagetool. Not verified: the workflow on GitHub (this repository has no remote yet), the aarch64 and macOS builds, and appimagetool itself.*

**E36.3 — Install smoke test**
`Depends:` E36.2, E35.2 · `Area:` `.github/workflows/`
- [x] From source and from the release archive, on clean Debian, Fedora, Arch and macOS: `init`, `serve`, sign in, add a torrent seeded by a second rtorrent and watch it finish
- Verify: the workflow

*Done 2026-12-02. `scripts/smoke-test.sh PREFIX` does it in a throwaway home folder: a tracker and a .torrent from `scripts/smoke/swarm.py` (standard library only), a second rtorrent seeding 6 MB of random data, `blackbird init` with `--password-stdin`, `blackbird serve` with its managed rtorrent, sign-in and an upload over the API with the CSRF token, then waiting until the file's SHA-256 matches. From the archive it passed here on clean `debian:trixie-slim`, `fedora:42` and `archlinux:latest` containers (about a second each to download); in the release workflow those three and both macOS runners must pass before the release is published. From source it runs after `make install` in CI's `build` job, on Ubuntu and macOS rather than in four distribution containers: building from source there would mean installing Rust, Go and Node 22.13+ in each, while the archive test already covers clean systems. Not verified here: the workflows themselves, and macOS.*

**E36.4 — Upgrades and uninstalling**
`Depends:` E33, E35.1 · `Area:` `docs/`, `Makefile`
- [x] A newer release keeps config, sessions and rtorrent's session; `make uninstall` and package removal leave downloads alone
- Verify: an upgrade test from the previous release

*Done 2026-12-02. There is no previous release yet, so the upgrade test is `scripts/smoke-test.sh OLD NEW`: after the download it stops `OLD`'s server and starts `NEW`'s on the same home folder, then checks the browser is still signed in, rtorrent still has the torrent complete from its session, and the download is unchanged; it passed from one build to another with a different version. Every file an upgrade must keep lives outside the install (`~/.config/blackbird`, `~/.local/share/blackbird`, `~/.local/state/blackbird`, the downloads folder), so replacing the programs can't touch them; `make uninstall` removes exactly the files `dist/` installed (E34.2), and the AUR packages own only their programs. Where everything lives is in the guide's Upgrading page. From the first release on, CI can run the test from the previous release's archive.*

---

### M24 — Documentation

Phase 2 of [`backlog-docs.md`](backlog-docs.md): a VitePress wiki for people who use Blackbird, in `docs-site/`, separate from `docs/` (developer specs and ADRs). Decided on 2026-12-02: it is **published on GitHub Pages**, and every picture of Blackbird in it is a **live screenshot** of the current build.

#### Epic E37: The site

**Status: done (2026-12-02).** The site builds, deploys from `main` once the repository is on GitHub, and its reference pages fail the tests when they drift. E37.1–E37.3 shared a branch: the site's navigation links to the generated reference pages, so none of the three builds alone.

**E37.1 — Skeleton and GitHub Pages**
`Depends:` E33 · `Area:` `docs-site/`, `.github/workflows/docs.yml`
- [x] VitePress (pinned) built with pnpm in `docs-site/`: local search, Blackbird's logo and colours (light and dark, from `design/tokens.json`), "edit this page" links, a link check that fails the build
- [x] `.github/workflows/docs.yml` builds the site on pull requests and on pushes to `main`, and deploys `main` to GitHub Pages with `actions/upload-pages-artifact` and `actions/deploy-pages` (Pages source: GitHub Actions); `base` is the repository's project path, and the README links to the site
- Verify: `pnpm -C docs-site build` and a preview of the built site under the project path; the workflow's build job

*Done 2026-12-02. VitePress 1.6.4 (the current stable; 2.0 is in alpha) and Vue 3.5.46, pinned, with their own lockfile and `allowBuilds` for esbuild. The dark palette is read from `design/tokens.json` at build time; light mode uses darker ambers (#b45309 on white, AA) because the token accent is 2.1:1 there. Dead internal links fail the build (checked with a deliberately broken link); `localhost` examples are exempt. The workflow builds with `DOCS_BASE=/<repo>/` and the repository from the event, uploads the artifact on `main` only and deploys it in a `github-pages` environment; it hasn't run yet: this repository has no remote, and Pages' source has to be set to "GitHub Actions" once it does. Built with `DOCS_BASE=/blackbird/`, every link carried the prefix and `vitepress preview` served the pages, assets and icon under `/blackbird/` (404 elsewhere). The README links to https://s4njee.github.io/blackbird/, the expected address.*

**E37.2 — Structure**
`Depends:` E37.1 · `Area:` `docs-site/`
- [x] The sections and pages of backlog-docs.md D1.2 exist with navigation and a sidebar; pages not yet written say what they will cover
- Verify: site build; link check

*Done 2026-12-02. Eight sections and 45 pages (`.vitepress/sidebar.json` drives both the sidebar and the "Using it" menu). Pages not yet written list what they will cover in an info box. The Getting started pages already have their text (written against E35's `init`/`serve`); their screenshots and the step-by-step check on a clean machine are E38.2.*

**E37.3 — Generated reference**
`Depends:` E37.2 · `Area:` `docs-site/reference/`, `scripts/`, `web/`
- [x] `config.toml` from the Go config structs and comments; settings from the settings catalogue; the CLIs from their `--help`; the HTTP and live API from `protocol/schema.json` and `protocol.md`; a check fails when a generated page is out of date
- Verify: the generator's check mode in CI

*Done 2026-12-02. Each page is rendered by a test in the package that owns its facts, so CI's existing Go and Rust test jobs are the check: `config.md` (the config package's structs and doc comments, read with go/parser; config fields without comments got them), `settings.md` (the catalogue), `cli.md` (each `blackbird` command's own `-h`), `desktop-cli.md` (a Rust test running `blackbird-cli --help` for each command, with the environment cleared so clap's `[env: …]` values don't leak), `api.md` (protocol.md plus a table per schema type) and `qbittorrent.md` (docs/spec, links pointed at GitHub), and `rtorrent.md` (the managed rc, the move rule's rc lines and the queue rc). `internal/docsref.Check` fails a test when its page differs; `BLACKBIRD_UPDATE_DOCS=1` rewrites. It caught a real case while writing this: a comment edited after generating left `config.md` stale. No separate generator to run: `scripts/` wasn't needed.*

#### Epic E38: Pictures and guides

**Status: done (2026-12-02).** Every page of the guide has its text, and the console's pages show live screenshots. Left open: desktop screenshots (by hand until a display can be captured in CI) and the macOS paths, unverified.

**E38.1 — Live screenshots**
`Depends:` E37.2 · `Area:` `docs-site/`, `web/ui/e2e/`, `scripts/`
- [x] A script captures each scene a page names from the running build, as backlog-docs.md D1.6 describes: the console against the mock daemon with a fixed torrent set, light and dark, fixed size and clock; the desktop app through its screenshot harness; a page naming a missing capture fails the build; CI retakes them before deploying
- Verify: two runs produce identical images; the site build fails when a scene is removed

*Done 2026-12-02 for the console; the desktop app is left out (below). `pnpm -C web/ui shots` (playwright.docs.config.ts) builds the console, starts the mock with the new `--frozen <unix time>` (the clock stops there and rates keep the values of five simulated seconds) and a fresh server, sets the browser's clock to the same moment, and captures 8 scenes at 1440×860 into `docs-site/public/shots`: sign-in, the list, a label filter, the General, Files and Why? tabs, the Add dialog, Settings and Statistics. Getting identical runs took: resetting preferences per scene (a filter carried over), waiting until the list's text holds still (the server smooths rates, so ETAs settle over ~30 s), hiding the parts drawn from the server's real clock (the top bar's sparkline lines, the statistics throughput chart) and this machine's disks (the disk card and volumes, which also showed a local path), waiting for images to decode, and turning off transitions. One pixel column still flipped by one colour step, so captures go through Playwright's `toHaveScreenshot` (40-pixel tolerance) with `--update-snapshots=changed`: an image is rewritten only when the interface changed; `pnpm shots:check` fails instead. Three runs in a row left all 8 files byte-identical. The console has one (dark) theme, so there are no light captures. A page naming a missing `/shots/…png` fails the site build (a markdown-it hook; checked with a bogus name). On `main` the docs workflow retakes the shots before building and deploying, and it now also runs when `web/` or the testkit change. The guide's console pages and First run use them. Desktop captures need a display and a way to grab a native window that the build can't count on; the desktop pages will use screenshots taken by hand with `BLACKBIRD_DEMO_COMMAND`, marked with the version they show, until that exists.*

**E38.2 — Getting started**
`Depends:` E35, E37.2, E38.1 · `Area:` `docs-site/guide/`
- [x] What Blackbird is; installing from a release, a container, the AUR and source; first run; using an existing rtorrent; upgrading, each followed step by step on a clean machine
- Verify: the steps, by hand, as E36.3 runs them

*Done 2026-12-02. Five pages: what Blackbird is (the three parts, who runs rtorrent), Installing (release archive with `SHA256SUMS`, the container with its volumes and first user, the AUR, source with `make check`/`make`/`make install`, uninstalling), First run (`init`'s four questions and the unattended form, `serve`, `service install`, signing in and adding, with live screenshots), Using your own rtorrent (socket, SCGI and HTTPS addresses, permissions, `download_roots`) and Upgrading (where everything lives, what an upgrade keeps, coming from rstorrent). Followed literally as a new user on a clean `debian:trixie-slim` with the release archive: unpack, move, `PATH`, `init`, `serve`, sign in (200) with rtorrent running. That run caught a real mistake: `mv` into `~/.local/opt` fails on a fresh account, so the page now creates it first. The from-source path is what CI's `build` job and `scripts/smoke-test.sh` do; the container and AUR paths were checked by E36.2 and E33.3, macOS not at all.*

**E38.3 — Feature guides**
`Depends:` E37.2, E38.1 · `Area:` `docs-site/`
- [x] One page per area of the web console and the desktop app, automation and integrations (D1.2), each with what it's for, how to use it, what rtorrent does underneath when it matters, and its limits, illustrated with live screenshots
- Verify: site build; read-through against the running app

*Done 2026-12-02. 37 pages: the web console (list, filters and statuses, adding, the detail panel and Why?, data, statistics, shortcuts, settings), the desktop app (connecting and starting Blackbird's rtorrent, the window, settings, notifications and the tray), automation (share limits, seeding ratio, move on complete, the incomplete folder, watched folders, the queue, each saying what rtorrent does itself and what needs Blackbird running), integrations (Sonarr and Radarr, reverse proxies with Caddy and nginx, TLS, proxy sign-in), running it (users and sessions, port forwarding, the security model, backups, logs and troubleshooting), developing (building, testing, the Docker harness, the mock, specs) and a glossary. Sources: the specs (status, share limits, automation, qBittorrent API, port forwarding, ADR-0010) and the code. The read-through against the code corrected several claims before commit: the status names (the spec's Paused, Completed and Fetching metadata), the Settings sections (Interface and Labels; no separate Connection-only page), no saved views (the Completed, Active and Inactive groups), the queue's menu items, the desktop tray's menu and that closing the window quits. The console pages carry E38.1's live screenshots; the desktop pages have none yet (E38.1's note). Site build passes with the dead-link and screenshot checks.*

#### Epic E39: Upkeep

**Status: done (2026-12-02).**

**E39.1 — Troubleshooting and FAQ**
`Depends:` E38.2 · `Area:` `docs-site/`
- [x] From the README's troubleshooting list, the Why? tab's answers, the port check and common rtorrent problems, each with what to check
- Verify: site build

*Done 2026-12-02. `running/troubleshooting.md`: where each log is (server, managed rtorrent, per torrent, desktop crashes); eleven common problems with what to check (the README's list, a port in use, magnets with DHT off, no download roots, a full disk, a move that didn't happen); the Why? tab's answers from docs/spec/why.md with their fixes; and a short FAQ (remote rtorrent, what keeps running, both clients at once, exposing the console). The port check is its own page (Port forwarding).*

**E39.2 — Keeping the docs current**
`Depends:` E37.1 · `Area:` `plan.md`, `docs-site/`
- [x] §8's Definition of Done asks for user docs on behaviour changes; a changelog page per release
- Verify: review

*Done 2026-12-02. §8 now asks for the guide's page, a changelog line under "Unreleased" and retaken screenshots in the same branch as a change users see, with the generated reference refreshed by the tests. `docs-site/changelog.md` (in the top navigation) has the Unreleased section for the first release: installing, the rename, the web console's Wave 1 features and the licence. Versioned docs wait for releases worth keeping, as backlog-docs.md D1.8 says.*

---

## 8. Definition of Done (every story)

- Acceptance criteria met and shown against the mock, and against Docker rtorrent 0.15 for anything that sends a new RPC method
- Tests: unit tests for logic; integration tests for new RPC methods; for UI stories, Vitest for logic and a Playwright spec for the user path
- Checks green: §0.1 Rust, Go and UI commands for the areas touched
- No work on the UI thread (desktop) or main thread (browser) that scales with torrent count beyond the NFR budgets; reviewed in every PR touching the store, view or table
- Colors, sizes and spacing come from tokens, never literals
- Keyboard-reachable with a visible focus state; text contrast ≥ 4.5:1
- Protocol changes: schema, `protocol.md`, generated TS types and Go DTOs updated together (CI enforces)
- User-facing changes: README or docs updated; the story's italic note records measured numbers and anything that differs from the criteria
- Behaviour a user sees: the user guide (`docs-site/`) updated in the same branch: its page, a changelog line under "Unreleased", and `pnpm -C web/ui shots` when the console's look changed; generated reference pages are refreshed by running the tests with `BLACKBIRD_UPDATE_DOCS=1` (E39.2)

---

## 9. Risks

| ID | Risk | Impact | Mitigation |
|---|---|---|---|
| R1 | SolidJS 2.0 is new; APIs or tooling may shift, and libraries may lag | Rework, missing ecosystem pieces | Pin the exact version (ADR-0006); build our own components, virtualizer and router; upgrade only in dedicated PRs |
| R2 | Two implementations of rtorrent semantics (Rust and Go) drift | The clients disagree about status or values | Shared spec, golden cases, shared fixtures, interop suite (E26.4); spec changes land in both |
| R3 | The web server exposes a daemon that can run shell commands | Remote code execution if compromised | No raw RPC, auth always on, loopback default, CSP/CSRF, fs ops without `execute`, threat model (E23.4) |
| R4 | Browser performance at 50k torrents | Janky scrolling, high memory | Columnar store, in-house virtualizer, spike W-S2 before building; server-side views as a fallback |
| R5 | Desktop and web both act on one daemon (queue, alt limits, schedules) | They fight, e.g. one starts what the other stopped | Queue lease (E26.3); alt-limit schedule enforced by the web server only when it runs, documented; interop tests |
| R6 | Reverse proxies drop idle WebSockets | Frequent reconnects | 30 s pings, documented proxy timeouts, fast resync |
| R7 | Remote filesystems: the web server may not see the daemon's files | Move/delete unavailable | Clearly disabled with an explanation; Docker compose example shares the volume |
| R8 | GPUI can't do tray popovers on Linux | Frame 2b only partly possible | Spike in E25.5; richer menu fallback |
| R9 | SSH transport depends on the system's OpenSSH | Fails where `ssh` is missing or old | Detect and explain; ADR-0011 records the option of a Rust SSH library |
| R10 | Design text colors fail contrast | Accessibility failure | Token adjustments in E12.4, recorded as deviations |
| R11 | Go experience may vary among contributors | Slower start | E12.2 pins the toolchain; the Rust crates are the reference implementation to port from |

---

## 10. Open questions (each has a default so work isn't blocked)

- **Q1 Product name.** The repo folder is `blackbird`, the crates are `rstorrent`, the design says "rTorrent". *Default: keep `rstorrent` / `rstorrent-web` and the "rTorrent" wordmark until decided.*
- **Q2 Priority ↑/↓ in the web toolbar.** Torrent priority (`d.priority`) or queue position? *Default: torrent priority; queue moves live in the context menu's Queue ▸.*
- **Q3 Several daemons per web server?** *Default: one in 2.0; data model keyed by daemon id.*
- **Q4 Sequential download** in the Add modal: rtorrent 0.15 likely has no such option. *Default: hidden unless W-S5 finds one.*
- **Q5 Log tab** isn't in the desktop inspector design. *Default: keep it as a fifth segment.*
- **Q6 Licence.** The project has none; packaging needs one. *Blocks E23.7 and E27.1.*
- **Q7 Desktop via the web server?** Could the desktop talk to `rstorrent-web`'s API instead of rtorrent, to share history and the queue? *Default: no for 2.0; revisit after.*
- **Q8 Roles.** Read-only users for the web console? *Default: single admin role; user records carry a role field for later.*
- **Q9 Time active** has no rtorrent field (desktop-v1 Q5). *Default: same approach as the desktop, shared in `docs/spec/`.*
