# rstorrent — Plan

A native desktop torrent client written in Rust with GPUI, using **rtorrent 0.15.x** as the backend engine. It must stay fast and usable with **thousands of torrents** (target 10,000; still works at 50,000).

- **Design reference:** [Torrent client — main window](https://claude.ai/artifact/8hYbSrouSmTXtfHCoQmV9H#page-dcb81aee8d83) (canvas `Main.dc.html`, 1440×900)
- **Design system:** mkit (`s4njee/mkit`, GPUI component kit). Tokens: Geist / Geist Mono, 12px dense UI, 4/8/12/16 spacing, 4/6/8 radii, 28px toolbar controls
- **Backend:** rtorrent 0.15.x over SCGI (Unix socket or TCP) or HTTP(S) `/RPC2`. XML-RPC is the baseline protocol. JSON-RPC is used when the daemon supports it (0.15.2+)

---

## 1. Scope

### In scope (v1.0)
- Connect to a local or remote rtorrent 0.15.x instance and manage its torrents
- The main window from the design: toolbar, filter sidebar, virtualized torrent table, five-tab detail pane, status bar
- Add torrents (file, magnet, drag & drop, URL), pause/resume/stop, remove (with or without data), recheck, move storage, set category
- File priorities, tracker management, peer view, client-side event log, speed history
- Global and alternative speed limits, a client-managed download queue
- Linux first (Wayland and X11), then macOS. Windows only if GPUI support allows

### Out of scope (v1.0)
- Embedding or bundling rtorrent. The user runs the daemon. We document an `rtorrent.rc` snippet
- Torrent creation, RSS auto-downloaders, web UI, search engines
- rtorrent 0.16+ specific features. Kept compatible where cheap and tracked as a risk

---

## 2. Design summary (from the reference)

| Region | Contents |
|---|---|
| **Toolbar** (28px icon buttons) | Add file (⌘O), Add magnet (⌘U) │ Resume (⌘R), Pause (⌘P), Remove (⌫, danger color) │ Queue up, Queue down · spacer · Filter field (240px, ⌘F) · global ↓/↑ rate · "Alt limits" toggle (pressed state) · Settings (⌘,) |
| **Sidebar** (176–192px) | **Status**: All, Downloading, Seeding, Completed, Paused, Queued, Stalled, Errored. Each has a colored dot and a count. **Categories**: folder icon + count. **Trackers**: globe icon + count, sorted by count |
| **Torrent table** (26px rows, sticky header, zebra striping, selected row = accent fill + 2px inset left bar) | `#` (queue pos), Name, Size, Progress (bar + %), Status (dot + label), Seeds `conn (swarm)`, Peers `conn (swarm)`, Down, Up, ETA, Ratio, Tracker, Added. Empty state: "No torrents match this filter." |
| **Detail pane** (272px, tabs) | **General**: piece map (200 cells), availability bar, 18 key/value pairs in 3 columns, 5-minute down/up speed chart with peak label. **Peers**: address, conn (BT/µTP), client, flags, progress, down, up, downloaded, relevance. **Files**: name, size, progress, priority, remaining. **Trackers**: URL, tier, status, seeds, peers, next announce, message (plus DHT/PeX/LSD pseudo-rows). **Log**: time, level, message |
| **Status bar** (24px, mono) | Connection state, DHT nodes, listen port + reachability, "N of M torrents", free space on the default download path, ↓/↑ total with caps, session totals |

**Status colors:** Downloading = accent-bright, Seeding/Completed = success, Paused/Queued = muted, Stalled = warning, Errored = danger.
**Theme:** the design uses a navy palette (`#182a4b` ground, `#032360` accent, `#7fa8ff` accent-bright, `#a9aed6` muted). We ship it as the default "Navy" theme built on mkit tokens, alongside mkit's built-in themes.

---

## 3. Architecture

### 3.1 Workspace layout

```
rstorrent/
├── crates/
│   ├── rtorrent-rpc/      # transport + codecs + typed commands. No GPUI dependency
│   ├── rstorrent-core/    # domain model, store, poll scheduler, diffing, derived state, queue, filters
│   ├── rstorrent-app/     # GPUI + mkit UI (binary: rstorrent)
│   ├── rstorrent-cli/     # headless debug CLI (list/add/stats/bench) built on core
│   └── rstorrent-testkit/ # mock rtorrent server, fixture generator, docker harness
├── docker/rtorrent-0.15/  # reproducible rtorrent 0.15.x image for integration tests
└── docs/                  # rtorrent.rc snippet, field mapping, ADRs
```

### 3.2 Data flow

```
 rtorrent ──SCGI/HTTP──▶ rtorrent-rpc ──▶ PollScheduler ──▶ Store (columnar, keyed by hash)
                                              ▲                    │  diffs (changed hashes + fields)
                                   CommandQueue (user actions)     ▼
                                              ▲            View model (filter → sort → index Vec<u32>)
                                              │                    │
                                        GPUI actions ◀── uniform_list renders visible rows only
```

- **Off the UI thread.** All network I/O, decoding and diffing run on a background executor. The UI receives a compact `StoreDelta` (changed row ids + changed field mask) and calls `cx.notify()` at most once per frame.
- **Store.** Rows live in a slab indexed by a dense `u32` id, with a `HashMap<InfoHash, u32>`. Hot numeric fields (rates, bytes, state flags) are held in struct-of-arrays so sort and aggregate are cache-friendly. Display strings (formatted size, rate, ETA) are cached per row and recomputed only when their source field changes.
- **View model.** It keeps the active filter and sort as a `Vec<u32>` of row ids. On a delta it re-tests only the changed rows against the filter. A full re-sort happens only if a changed field is the sort key. Otherwise each changed row is moved incrementally (binary search + rotate).
- **Rendering.** GPUI `uniform_list` (fixed 26px rows), so per-frame cost depends on the viewport, not on the torrent count. Sidebar counts are maintained incrementally from deltas.

### 3.3 Polling strategy (rtorrent has no push events)

rtorrent is single-threaded. A heavy `d.multicall2` over 10k torrents every second would stall the daemon. So polling is tiered and adaptive:

| Tier | What | Default interval | Method |
|---|---|---|---|
| T0 Visible + selected | ~40 visible rows + the selected torrent's dynamic fields | 1 s | `system.multicall` by hash |
| T1 Active | Torrents with traffic or hash-checking | 1 s (≤ 5k torrents), 2 s above | Custom view `rstorrent_active` (filter `or={d.up.rate=,d.down.rate=,d.hashing=}`), refreshed with `view.filter_all` and fetched in the same round trip (ADR-0003). The built-in `active` view is not usable (S2) |
| T2 All, slim | hash, state, is_active, complete, rates, completed_bytes, message, peers connected (≤ 10 fields) | 5 s below 5k torrents, 10 s at 10k, scaled linearly above | `d.multicall2 "" main` |
| T3 Static | name, size, chunk size, directory, label, load date, tracker host, creation date | on new hash + every 10 min | `d.multicall2` |
| T4 Swarm | tracker scrape seeds/leechers + failure counts for every torrent | 60 s | One `d.multicall2` with a flattened `cat="$t.multicall=…"` column (spike F10): about 40 ms at 10k |
| Detail | peers / files / trackers / bitfield / chunks_seen of the selected torrent, for the open tab only | 1–2 s | `p.multicall`, `f.multicall`, `t.multicall`, `d.bitfield`, `d.chunks_seen` |
| Global | global rates, totals, limits, DHT stats, listen port | 1 s | `system.multicall` |

The scheduler measures round-trip time per call and backs off when daemon latency rises (target: RPC busy time < 10% of wall time). Intervals are configurable.

### 3.4 Status derivation

| UI status | Rule (evaluated in core, unit-tested) |
|---|---|
| Checking | `d.is_hash_checking = 1` (not in the design's sidebar; see open question Q1) |
| Errored | `d.message` non-empty and matching an error class (tracker failure is *not* errored unless every tracker is failing and there are no peers), or a storage/hash failure. Storage errors at start are **silent over RPC** and look like a pause (S1 F6), so we need a mitigation such as tagging rstorrent's own pauses (`d.custom=rstorrent.paused`) |
| Queued | the app queue flag is set (`d.custom=rstorrent.queued`) and the torrent is stopped |
| Paused | `d.state = 1` and `d.is_active = 0`, or `d.state = 0` and incomplete. Flagged *external* when rstorrent didn't tag the pause (`d.custom=rstorrent.paused`): maybe a silent failed start (F6) |
| Downloading | active, incomplete, and not stalled |
| Stalled | active, incomplete, down rate = 0 for ≥ 60 s (configurable) |
| Seeding | active and complete |
| Completed (filter) | `d.complete = 1` regardless of state. A stopped complete torrent shows status "Completed". Closed torrents report `d.complete = 0` (S1 F5), so use `d.timestamp.finished > 0` or the last value seen while open |

### 3.5 Field mapping (initial; confirmed in spike S1)

| UI | rtorrent |
|---|---|
| Name, Size, Progress | `d.name`, `d.size_bytes`, `d.completed_bytes` / `d.size_bytes` |
| Seeds / Peers | connected: `d.peers_complete`, `d.peers_accounted`; swarm: max(`t.scrape_complete`), max(`t.scrape_incomplete`) |
| Down / Up | `d.down.rate`, `d.up.rate` |
| ETA | `d.left_bytes` / smoothed down rate |
| Ratio | `d.ratio` / 1000 |
| Tracker | host of the first enabled tracker (`t.url`, `t.is_enabled`) |
| Added | `d.load_date`, falling back to `d.custom=addtime` (ruTorrent convention) |
| Category | `d.custom1` (ruTorrent-compatible label) |
| Queue position | `d.custom=rstorrent.qpos` |
| Pieces / availability | `d.bitfield`, `d.chunks_seen`, `d.size_chunks`, `d.chunk_size`, `d.completed_chunks` |
| Save path, info hash | `d.directory`, `d.hash` |
| Per-torrent limits | throttle groups via `d.throttle_name.set` |
| Free space | `d.free_diskspace` (works remotely, S1 F2) |
| Wasted | `d.skip.total` |

The full verified mapping is in [docs/field-mapping.md](docs/field-mapping.md).

### 3.6 Key technical decisions (ADRs to write in M0)
1. **GPUI version:** pin the exact GPUI revision mkit uses. Upgrade only with mkit.
2. **Async runtime:** the RPC crate is runtime-agnostic (`futures-io` + `async-net`) so it runs on GPUI's background executor without a second runtime.
3. **XML parsing:** a streaming decoder (`quick-xml`) that writes straight into typed rows, without building a generic `Value` tree for multicall responses.
4. **Secrets:** HTTP basic-auth passwords go in the OS keyring (`keyring` crate, Secret Service / Keychain), never in the config file.
5. **Config:** `~/.config/rstorrent/config.toml` (connection profiles, columns, theme, polling, queue, shortcuts) plus `state.toml` (window geometry, splitter sizes, last filter).

---

## 4. Non-functional requirements

| ID | Requirement | Target |
|---|---|---|
| NFR-1 | Cold start to a fully populated table, 10k torrents, local socket | ≤ 2.0 s (XML-RPC), ≤ 1.0 s (JSON-RPC) |
| NFR-2 | Scroll / resize frame time, 10k torrents, 1 Hz updates | p95 ≤ 8 ms, p99 ≤ 16 ms |
| NFR-3 | Change sort column or filter, 10k torrents | ≤ 50 ms to repaint |
| NFR-4 | Typing in the name filter (per keystroke) | ≤ 16 ms |
| NFR-5 | Client resident memory, 10k torrents | ≤ 250 MB |
| NFR-6 | Client CPU in steady state, 10k torrents, window visible | ≤ 5% of one core |
| NFR-7 | Load on rtorrent from polling | RPC busy time ≤ 10% of wall time at 10k |
| NFR-8 | 50k torrents | functional; intervals auto-scale; NFR-2 still holds |
| NFR-9 | Action latency (pause/resume reflected in UI) | ≤ 300 ms local (optimistic update + confirmation) |
| NFR-10 | Accessibility | full keyboard operation; visible focus ring; text contrast ≥ 4.5:1 in every theme |
| NFR-11 | Resilience | daemon restart or network drop never crashes the UI; auto-reconnect with backoff |

---

## 5. Milestones overview

| Milestone | Goal | Epics | Exit demo |
|---|---|---|---|
| **M0 Foundations** | Workspace, CI, test harness, spikes | E0 | `cargo test` green in CI against dockerized rtorrent 0.15 |
| **M1 RPC client** | Talk to rtorrent reliably and fast | E1 | `rstorrent-cli list` prints 10k torrents in < 1.5 s |
| **M2 Data engine** | Live, diffed, derived model at scale | E2 | `rstorrent-cli watch` streams deltas for 10k torrents at NFR-6/7 |
| **M3 Main window** | App shell + virtualized torrent table | E3, E4 | Scroll 10k live torrents at 60 fps |
| **M4 Filter & search** | Sidebar + search per design | E5 | Filter counts update live; search per keystroke ≤ 16 ms |
| **M5 Torrent actions** | Add / control / remove | E6 | Add, pause, resume, remove-with-data end to end |
| **M6 Detail pane** | General, Peers, Files, Trackers, Log | E7 | All five tabs live for the selected torrent |
| **M7 Bandwidth, settings, status bar** | Limits, alt limits, preferences | E8, E9 | Alt-limits toggle changes daemon throttles; settings persist |
| **M8 Queue** | Client-managed download queue | E10 | Max-active-downloads enforced; up/down reorders |
| **M9 Hardening & release** | Perf, resilience, a11y, packaging | E11 | 1.0 release: AUR package + AppImage |

Dependencies: M0 → M1 → M2 → M3 → (M4, M5, M6 in parallel) → M7 → M8 → M9. M4, M5 and M6 touch different UI regions and can be built by separate people.

---

## 6. Epics, user stories and acceptance criteria

Story IDs are `E<epic>.<n>`. "⌘" means Cmd on macOS and Ctrl on Linux.

---

### M0 — Foundations

#### Epic E0: Project foundations

**Status: done (2026-10-31).** Results: [docs/spikes/README.md](docs/spikes/README.md). Decisions: ADR-0001 to ADR-0004 in `docs/adr/`.

**E0.1 — Workspace & CI**
*As a developer, I want a Cargo workspace with CI, so that every change is built, linted and tested automatically.*
- [x] Workspace contains the five crates from §3.1. `rstorrent-app` builds a `rstorrent` binary that opens an empty GPUI window
- [x] CI runs `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test` on Linux. macOS is added in M9 *(workflow in `.github/workflows/ci.yml`. Verified locally, not yet on GitHub: the repo has no remote)*
- [x] GPUI and mkit are pinned (git rev or exact version) and the pin is recorded in ADR-1
- [x] `cargo deny` checks licenses and advisories

**E0.2 — Dockerized rtorrent 0.15**
*As a developer, I want a reproducible rtorrent 0.15.x instance, so that integration tests run against the real daemon.*
- [x] `docker/rtorrent-0.15` builds rtorrent and libtorrent 0.15.x from tagged sources with the tinyxml2 XML-RPC backend (plus JSON-RPC where the tag supports it)
- [x] It exposes SCGI on a Unix socket (bind-mounted) and on TCP, and ships an nginx `/RPC2` sidecar with basic auth for HTTP tests
- [x] `cargo test --features integration` starts the container, waits for `system.client_version`, runs, and tears down
- [x] The rtorrent version in use is printed in the test output

**E0.3 — Fixture generator**
*As a developer, I want to generate N synthetic torrents, so that I can test at 1k / 10k / 50k scale.*
- [x] `rstorrent-testkit gen --count 10000 --out DIR` creates valid `.torrent` files (random small payloads, mixed single/multi-file, varied trackers and labels)
- [x] `rstorrent-testkit load` bulk-loads them into the docker daemon in ≤ 2 min for 10k
- [x] Loaded torrents cover every status in §3.4 (some complete, some partial, some with failing trackers) *(Seeding, Downloading/Stalled, Paused, Stopped, Completed, Queued and a silent storage error. Hash-checking and magnet-without-metadata are only in the mock)*

**E0.4 — Mock rtorrent server**
*As a developer, I want an in-process mock that speaks SCGI XML-RPC/JSON-RPC, so that UI and perf tests don't need Docker.*
- [x] The mock implements the subset of methods we use (§3.5), backed by a simulated model with changing rates and progress
- [x] Latency and error injection are configurable (timeouts, faults, dropped connections)
- [x] It can serve 50k simulated torrents

**E0.5 — Technical spikes** (time-boxed, each ends in an ADR)
- [x] **S1 Field audit:** confirm every method in §3.5 exists in 0.15.x with the expected types and units (bytes vs KiB for throttles, `d.load_date`, free disk space, `d.chunks_seen` format). Output: `docs/field-mapping.md`
- [x] **S2 Active view:** measure built-in `active`/`leeching`/`seeding`/`hashing` views vs a custom `view.add` + `view.filter` for T1 polling. Pick the most accurate with the lowest daemon cost
- [x] **S3 Multicall cost:** benchmark `d.multicall2` over 10k torrents with 10 / 25 fields, XML vs JSON, socket vs TCP. Record daemon CPU and latency to set T2/T3 defaults
- [x] **S4 GPUI table:** prototype `uniform_list` with 13 columns, 10k rows, column resize, and confirm NFR-2 headroom

---

### M1 — RPC client

#### Epic E1: rtorrent RPC client (`rtorrent-rpc`)

**Status: done (2026-10-31)**, except the first-run dialog, which moved to M3. Exit demo: `rstorrent-cli list` over 10,050 real torrents takes 91 ms (JSON) and 109 ms (XML) end to end. Decisions: ADR-0005.

**E1.1 — SCGI transport**
*As the app, I want to send requests over SCGI on a Unix socket or TCP, so that I can reach a local or LAN rtorrent.*
- [x] Supports `unix:///path/to/rpc.socket` and `scgi://host:port`
- [x] Correct netstring headers (`CONTENT_LENGTH`, `SCGI 1`, `CONTENT_TYPE`). Handles responses with and without a `Status:` header
- [x] A connection-per-request pool with a configurable concurrency limit (default 2, to protect the single-threaded daemon)
- [x] Per-request timeouts (default 10 s, multicall 30 s). A timeout returns a typed error and never hangs the poller *(bulk calls are `*multicall*` and `view.filter_all`)*

**E1.2 — HTTP(S) transport**
*As a user with rtorrent behind nginx/ruTorrent, I want to connect over HTTPS with basic auth, so that I can manage a seedbox remotely.*
- [x] Supports `https://host/RPC2` with basic auth. TLS via rustls with system roots, plus an opt-in "accept this certificate" pin
- [x] Password comes from the OS keyring *(`KeyringStore`, keyring 4 / Secret Service. Exercised through the CLI, not by automated tests, to avoid prompting the desktop keyring)*
- [x] HTTP keep-alive is reused across polls

**E1.3 — XML-RPC codec**
*As the app, I want a fast XML-RPC encoder/decoder, so that large multicall responses decode quickly.*
- [x] Encodes string, i4/i8, boolean, double, base64, array, struct
- [x] Streaming decode of `d.multicall2` responses into typed rows without an intermediate tree
- [x] Decodes the 10k × 25-field fixture in ≤ 150 ms (release build, reference machine) *(streaming: 24 ms XML, 3 ms JSON. Tree decoder: 38 / 7 ms)*
- [x] Faults map to `RpcError::Fault { code, message }`
- [x] Fuzz target (`cargo fuzz`) for the decoder, run for 10 minutes without panics *(5 targets: `xmlrpc`, `rows`, `jsonrpc`, `scgi`, `http`. The first `scgi` run found a length overflow (`CONTENT_LENGTH = usize::MAX`), and the same overflow class in the HTTP client. Both are fixed with a 1 GiB body cap. Afterwards all 5 ran 10 min clean, 10–28M runs each. CI runs a 60 s smoke per target)*

**E1.4 — JSON-RPC codec & negotiation**
*As the app, I want to use JSON-RPC when the daemon supports it, so that polling is cheaper.*
- [x] On connect, the client probes `system.client_version` and JSON-RPC support, choosing JSON-RPC when available unless the user forces XML-RPC
- [x] Both codecs pass the same conformance test suite
- [x] The negotiated protocol is shown in connection details and logs

**E1.5 — Typed command layer**
*As a core developer, I want typed builders for commands and multicalls, so that field lists and decoding can't drift apart.*
- [x] A `Field` enum (e.g. `Field::DownRate`) maps to a method string and a decoder. A multicall is built from `&[Field]` and decodes into a row struct
- [x] Wrappers for `system.multicall`, `d.multicall2`, `t/p/f.multicall`, `load.*`, `d.*.set`, `throttle.*`
- [x] Unit tests cover every wrapper against recorded fixtures *(18 responses recorded from 0.15.7 in `crates/rtorrent-rpc/tests/fixtures`. Every `d/t/f` field's kind is verified against the real daemon. `p.*` kinds only against the mock, because the test daemon has no peers)*

**E1.6 — Connection profiles**
*As a user, I want to save several rtorrent connections, so that I can switch between my desktop and my seedbox.*
- [x] A profile has name, transport URL, auth user, keyring reference, protocol preference, and a "local filesystem" flag (enables local file operations)
- [x] A "Test connection" action reports version, protocol, latency and torrent count, or a clear error ("socket not found", "permission denied", "401", "not rtorrent")
- [x] First run with no profile shows a connection dialog *(done in M3, E3.1)*
- [x] It auto-detects common socket paths (`~/.local/share/rtorrent/rpc.socket`, `/run/rtorrent/rpc.socket`, `~/rtorrent/.rtorrent.sock`) *(`detect_sockets`, which also reads `network.scgi.open_local` from rtorrent.rc)*
- [x] An unsupported rtorrent version shows a warning but does not block

**E1.7 — Debug CLI**
*As a developer, I want `rstorrent-cli`, so that I can exercise the RPC layer without the UI.*
- [x] `list`, `stats`, `add <file|magnet>`, `call <method> [args…]`, `bench multicall --fields N`
- [x] `--profile` / `--url` flags. JSON output option

---

### M2 — Data engine

#### Epic E2: Live torrent model (`rstorrent-core`)

**Status: done (2026-10-31).** Exit demo: `rstorrent-cli watch` against 10,050 real torrents. Initial sync 289 ms, client CPU 0.1% of a core, daemon RPC busy 2.3% average. Rules refined on the way (§3.4): Paused carries an *external pause* flag (F6), completion is sticky while closed (F5), and dead trackers only make *downloading* torrents Errored.

**E2.1 — Store**
*As the UI, I want a single in-memory store of all torrents, so that every view reads consistent data.*
- [x] Rows are keyed by info-hash with dense `u32` ids. Removed torrents free their ids. Ids stay stable for the lifetime of a row
- [x] Struct-of-arrays for hot numeric fields. Strings are interned or `SharedString` *(`Hot`/`Cold` parallel arrays. Categories, hosts, paths and messages are interned `Arc<str>`)*
- [x] Applying a poll result produces a `StoreDelta { added, removed, changed: Vec<(id, FieldMask)> }`
- [x] Applying a 10k-row T2 result takes ≤ 10 ms when nothing changed and ≤ 25 ms when everything changed *(2.2 ms either way, release build)*

**E2.2 — Poll scheduler**
*As a user, I want data to feel live without overloading rtorrent, so that the daemon stays responsive with thousands of torrents.*
- [x] Implements tiers T0–T4, Detail and Global from §3.3, with configurable intervals *(T4 uses the flattened tracker columns from spike F10, so it is one `d.multicall2` for all torrents)*
- [x] The UI reports visible row ids and the selected torrent and open tab to the scheduler (T0 / Detail)
- [x] Adaptive back-off: if measured RPC busy time is > 10% for 10 s, T2/T4 intervals double, up to a cap. They recover when load drops
- [x] When the window is minimized or hidden, only Global and T1 continue, at 5 s
- [x] NFR-7 is verified at 10k against Docker; NFR-8 against the mock at 50k *(10,050 real torrents: initial sync 289 ms, RPC busy 2.3% average / 4.7% peak, client CPU 0.1%. 10k mock with 2.5k changes/2 s: client CPU 0.3%. 50k mock: sync 712 ms, Full auto-scales to 50 s, busy 2.8%, client CPU 1.1%)*

**E2.3 — Derived state**
*As a user, I want statuses, ETAs and aggregates that match what I expect, so that I can trust the list.*
- [x] Status rules from §3.4 are implemented and table-tested, including edge cases (magnet still fetching metadata, size 0; hash-check in progress; complete but stopped)
- [x] ETA uses an exponentially smoothed down rate (α configurable). Shows `∞` when seeding with no limit and `—` when inactive *(core gives `eta_secs: None` outside downloading. The `∞`/`—` rendering is M3's table)*
- [x] Swarm seeds/peers use the max scrape across trackers. They show `?` until first scraped *(`None` until scraped; disabled trackers are ignored)*
- [x] Global aggregates (count per status, category, tracker; total rates) update incrementally from deltas and match a full recount in a property test *(300-step randomized test, plus a recount check after every engine run)*

**E2.4 — Optimistic actions & command queue**
*As a user, I want actions to apply instantly, so that the UI feels responsive even on a slow link.*
- [x] User commands go through a `CommandQueue` with priority over polling *(`EngineHandle::send`. Commands are drained before each polling round and wake the loop)*
- [x] An optimistic status is applied immediately and reconciled on the next poll. On failure it reverts and raises an error toast with the rtorrent fault message
- [x] Bulk actions on N selected torrents are sent as one `system.multicall`, chunked by 500

**E2.5 — Speed history**
*As a user, I want a 5-minute speed graph, so that I can see trends.*
- [x] Ring buffers of 300 × 1 s samples for global rates and for every torrent that was active in the last 5 minutes. Inactive torrents release their buffers
- [x] Memory for history at 10k torrents with 500 active is ≤ 10 MB

**E2.6 — Client event log**
*As a user, I want a per-torrent log, so that I can see what happened. rtorrent doesn't expose one over RPC.*
- [x] Core emits log entries on state transitions (added, started, paused, completed, errored, hash check started/finished), on `d.message` changes, and on failed user commands
- [x] Bounded per torrent (default 200 entries) and globally (10k). Levels: info, warn, error
- [x] Optionally persisted to `~/.local/state/rstorrent/events.log` (off by default)

**E2.7 — Reconnection**
*As a user, I want the client to recover when rtorrent restarts, so that I don't have to restart the app.*
- [x] On transport errors the connection state goes `Connected → Reconnecting (attempt n, next in Xs) → Connected`, with exponential backoff (1 s → 30 s)
- [x] The last-known data stays visible and is marked stale (dimmed rates, status bar shows "Reconnecting…"). Actions are disabled while disconnected *(core keeps the store and emits `ConnectionState::Reconnecting`. Dimming, the status bar and disabling actions are M3)*
- [x] After reconnecting, a full T2+T3 resync runs and the delta is correct (removed torrents disappear, new ones appear)

---

### M3 — Main window

**Status: done (2026-10-31)**, except the items marked open below, each recorded against the milestone that owns it. The app connects to rtorrent, shows 10k live torrents in the design's layout, and passes the contrast, interaction (headless GPUI) and frame-time checks.

#### Epic E3: App shell & theming

**E3.1 — Window & layout**
*As a user, I want the window laid out like the design, so that the client feels familiar and dense.*
- [x] Toolbar / sidebar / table / detail pane / status bar regions with the sizes from §2
- [x] The sidebar and detail pane are resizable via splitters and collapsible (`⌘B` sidebar, `⌘J` detail pane). Sizes persist in `state.toml`
- [x] Window size, position and maximized state persist across launches *(size and maximized state persist. Position is restored where the platform allows it: X11 and macOS do, Wayland compositors place windows themselves)*
- [x] Minimum window size 900×560. The toolbar wraps below 1100px, as the design allows
- [x] First run with no profile shows the connection dialog (moved from E1.6): socket auto-detect (`rstorrent_core::detect_sockets`), Test connection (`test_connection`), and the HTTPS "accept this certificate" prompt (`tls::probe_fingerprint`)

**E3.2 — Theme**
*As a user, I want the Navy theme from the design plus mkit's themes, so that the app looks right and I can choose light or high contrast.*
- [x] "Navy" theme reproduces the design's palette and maps onto mkit token names (background, surface, text, text-muted, border, accent, success, warning, danger, disabled, muted)
- [x] mkit themes (shadcn dark/light, Dark, Light, High contrast) are selectable. "Follow system" switches light/dark
- [x] Geist and Geist Mono are bundled. Numerals use tabular figures wherever values update live
- [x] All text meets 4.5:1 contrast in every theme (checked by a test that walks the token table)

**E3.3 — Actions & shortcuts**
*As a keyboard user, I want every toolbar function on a shortcut, so that I can work without the mouse.*
- [x] GPUI actions with default bindings: Add file ⌘O, Add magnet ⌘U, Resume ⌘R, Pause ⌘P, Remove ⌫/Delete, Remove with data ⇧⌫, Filter ⌘F, Settings ⌘,, Select all ⌘A, Queue up ⌘↑, Queue down ⌘↓, Recheck ⌘⇧R *(all actions and bindings exist (`secondary` = ⌘/Ctrl). Add file/magnet, Remove, Settings and Queue stay disabled until M5/M7/M8 implement them)*
- [x] Toolbar buttons show a tooltip with label + shortcut and an `aria`-equivalent accessible label
- [x] Buttons are disabled when no torrent is selected or the action doesn't apply
- [x] Bindings can be overridden in config *(`[keys]` in config.toml, e.g. `Resume = "ctrl-shift-s"`)*

#### Epic E4: Torrent table

**E4.1 — Virtualized list**
*As a user with thousands of torrents, I want the list to scroll smoothly, so that the app stays usable at scale.*
- [x] Built on `uniform_list` with 26px rows. Only visible rows are built per frame
- [x] All 13 columns from the design render with the specified alignment, mono/tabular fonts, colors and progress bar
- [x] Zebra striping. The selected row uses the accent fill + 2px accent-bright inset bar. Hover fill
- [x] The visible row range is published to the poll scheduler (T0)
- [x] NFR-2 is met at 10k with 1 Hz updates (measured with a frame-time overlay in debug builds) *(`RSTORRENT_FRAME_STATS=1 RSTORRENT_AUTOSCROLL=<rows/frame>` prints percentiles. Real daemon, 10k torrents: p95 7.1–7.6 ms, p99 7.8–13.9 ms at 144 Hz. 10k mock with ~2.5k changes/2 s: scrolling p95 7.1 ms / p99 7.3 ms. Idle under churn, 16 of 18 windows within p95 7.6 ms; two reached p95 8.3 and 12.3 ms)*

**E4.2 — Sorting**
*As a user, I want to sort by any column, so that I can find the biggest, fastest or newest torrents.*
- [x] Click a header to sort, click again to reverse. A chevron shows direction (as on Name in the design)
- [x] Stable sort with name as the tie-breaker. Status sorts by a fixed order (Errored, Downloading, Stalled, Seeding, Queued, Paused, Completed)
- [x] Live updates keep the sort order without full re-sorts unless the sort key changed (§3.2). Optionally, "freeze order while hovering" so rows don't jump under the cursor
- [x] NFR-3 is met at 10k. Sort persists

**E4.3 — Selection**
*As a user, I want multi-select, so that I can act on many torrents at once.*
- [x] Click selects. ⌘-click toggles. ⇧-click selects a range. ⌘A selects all visible rows. ↑/↓ and PgUp/PgDn/Home/End move; with ⇧ they extend
- [x] Selection is held by info-hash and survives re-sorts, filtering and refreshes
- [x] The detail pane shows the focused row. A header shows "N selected" when more than one is selected
- [x] Escape clears the selection

**E4.4 — Columns**
*As a user, I want to choose, resize and reorder columns, so that the table fits my workflow.*
- [x] Right-clicking the header shows a column visibility menu. Columns can be resized by dragging (with a minimum width) and reordered by dragging
- [x] Extra optional columns: Downloaded, Uploaded, Remaining, Save path, Category, Label, Completed on, Info hash, Upload limit, Download limit *(Downloaded, Uploaded, Remaining, Save path, Category (= label), Completed on, Info hash. The upload/download limit columns arrive with per-torrent limits (E8.3))*
- [x] Layout persists. "Reset columns" restores the design defaults

**E4.5 — Row context menu**
*As a user, I want a right-click menu on rows, so that I can reach less common actions.*
- [x] Items: Resume, Pause, Stop, Force recheck, Force reannounce, Set category ▸, Move storage…, Speed limits…, Queue ▸ (top/up/down/bottom), Copy ▸ (name, magnet link, info hash, save path), Open folder (local profiles only), Remove, Remove with data *(Resume, Pause, Stop, Force recheck/reannounce, Copy ▸ and Open folder (local profiles) work. Set category, Move storage and Remove land in M5, Speed limits in M7, Queue in M8)* *(all present since M8)*
- [x] Actions apply to the whole selection
- [ ] Destructive items use the danger color *(mkit's `MenuItem` has no per-item color; needs a change in mkit)*

**E4.6 — Empty & loading states**
- [x] With no torrents: an empty state with "Add torrent" and "Add magnet" buttons *(buttons since M5)*
- [x] When a filter matches nothing: "No torrents match this filter." plus a "Clear filter" link *(since M4)*
- [x] While first loading: skeleton rows and "Loading N torrents…" in the status bar *(M9 follow-up)*

---

### M4 — Filter & search

**Status: done (2026-10-31)**, except the accessibility role (E11.3). Found on the way: `uniform_list`'s measuring pass made the table re-render forever. That was fixed; the app now idles at 1.3% of a core with 10k torrents.

#### Epic E5: Sidebar filters & search

**E5.1 — Status filters**
*As a user, I want status filters with live counts, so that I can see at a glance what's downloading, stalled or broken.*
- [x] All, Downloading, Seeding, Completed, Paused, Queued, Stalled, Errored, each with a colored dot and a tabular count, as in the design *(Checking appears only while a torrent is hash-checking (plan Q1))*
- [x] Counts update live and match the derived status (verified against a full recount in tests)
- [ ] The selected filter shows the accent fill and medium weight, and is announced as pressed *(the visuals are done; GPUI exposes no accessibility tree to announce state to)*

**E5.2 — Category filters**
*As a user, I want to filter by category, so that I can separate ISOs, media and archives.*
- [x] Categories come from `d.custom1`. "Uncategorized" is shown when any torrent has none
- [x] Right-click a category to rename it (bulk `d.custom1.set`), delete it (clears the label), or set its default save path *(rename relabels every torrent and carries the save path over. Paths are kept in config.toml `[category_paths]` for the M5 Add dialog)*
- [x] Dragging selected torrents onto a category assigns it

**E5.3 — Tracker filters**
*As a user, I want to filter by tracker, so that I can manage per-tracker ratio rules.*
- [x] Grouped by tracker host (subdomains are collapsed with a configurable public-suffix rule), sorted by count. Long names are ellipsized with a full-name tooltip *(registrable domain (built-in two-level public-suffix list); `collapse_trackers` in state.toml turns it off)*
- [x] "Errored trackers" pseudo-entry for torrents whose trackers are all failing *(shown as "All trackers failing")*

**E5.4 — Combining filters**
*As a user, I want status, category and tracker filters to combine, so that I can ask "stalled Linux ISOs on archive.org".*
- [x] One selection per section. Sections combine with AND. Clicking a selected entry deselects it. "All" clears the status section
- [x] Counts in each section reflect the other sections' active filters (faceted counts). This can be turned off for speed at > 20k torrents *(`faceted_counts` in state.toml; one O(n) pass shared with filtering)*

**E5.5 — Name search**
*As a user, I want to type to filter by name, so that I can find a torrent instantly.*
- [x] ⌘F focuses the field. Escape clears it and returns focus to the table
- [x] Case-insensitive substring match, with multiple space-separated terms combined with AND. Optional prefixes: `tracker:`, `cat:`, `path:`, `hash:`
- [x] NFR-4 is met at 10k (precomputed lowercase names; the search runs off the UI thread if it exceeds 4 ms) *(worst keystroke over 10k rows: 1.6 ms (release). Off-thread search wasn't needed)*
- [x] The status bar shows "N of M torrents"

**E5.6 — Persistence**
- [x] The last selected filters and search are restored on launch (optional, on by default)

---

### M5 — Torrent actions

**Status: done (2026-10-31)**, except: a folder tree and recent save paths in the Add dialog (the file list is flat; moved to M6 with the Files tab tree), "Add to top of queue" (M8), merging trackers into a duplicate (M6, Trackers tab), downloading HTTP(S) `.torrent` URLs in the client rather than letting rtorrent fetch them (M9), Pause all / Resume all (M7), and the category on the General tab (M6). GPUI only delivers dropped *files*, so dropping magnet text isn't possible. Found on the way: the mock gave multi-file torrents their parent directory instead of their own folder, unlike rtorrent; the remove-with-data guard rightly refused such paths as shared. The mock now matches rtorrent.

#### Epic E6: Adding and controlling torrents

**E6.1 — Add torrent file**
*As a user, I want to add `.torrent` files, so that I can start downloads.*
- [x] ⌘O opens a native file picker with multi-select
- [x] An Add dialog shows name, size, file tree with checkboxes and priorities, save path (with recent paths and the category default), category, "Start immediately", "Add to top of queue", and "Skip hash check" (only when the data exists). *The tree and recent paths landed in M6, queue position in M8*
- [x] Sent via `load.raw` / `load.raw_start` (base64), with `d.directory.set`, `d.custom1.set`, priorities and queue position applied as load commands, so a remote daemon needs no file access
- [x] Multiple files can be added with shared settings ("Apply to all")
- [x] A duplicate info-hash shows "Already added" and offers to merge trackers. *Merging landed in M6*

**E6.2 — Add magnet / URL**
*As a user, I want to paste a magnet link or URL, so that I can add torrents from the browser.*
- [x] ⌘U opens a dialog with a multi-line field (one link per line). It pre-fills from the clipboard if it holds a magnet link
- [x] Magnets go through `load.start` / `load.normal` with the same options as E6.1 (minus the file tree). While metadata is fetching the row shows "Fetching metadata"
- [x] HTTP(S) `.torrent` URLs are downloaded by the client and sent as raw data. *Landed in M9*
- [x] The app registers as the `magnet:` handler and the `.torrent` MIME handler (desktop file on Linux). A second launch forwards the link to the running instance

**E6.3 — Drag & drop**
- [x] Dropping `.torrent` files or magnet text anywhere on the window opens the Add dialog. *Files only: GPUI doesn't deliver dropped text*
- [x] A drop target overlay shows while dragging

**E6.4 — Start / pause / stop / recheck**
*As a user, I want to control torrents individually or in bulk, so that I can manage bandwidth and storage.*
- [x] Resume (`d.start` / `d.resume`), Pause (`d.pause`), Stop (`d.stop` + `d.close`), Force recheck (`d.check_hash`), Force reannounce (`d.tracker_announce`)
- [x] Each applies to the full selection as one multicall (E2.4) and meets NFR-9
- [x] "Pause all" and "Resume all" are in the application menu. *M7: in the gear menu and as shortcuts; Linux has no application menu*

**E6.5 — Remove**
*As a user, I want to remove torrents with or without their data, without accidents.*
- [x] Remove (⌫) asks for confirmation, with a "Don't ask again" option for torrent-only removal. It calls `d.erase`
- [x] Remove with data (⇧⌫) always confirms, shows the total size and the first five paths, and needs an explicit danger button
- [x] Data deletion on a local profile moves files to the system trash by default (permanent delete is a setting). On a remote profile it runs a guarded `execute` delete. It refuses if the path is outside the configured download roots, is a root/home directory, or is shared with another torrent. *The setting is `trash_on_delete` in the state file until the Settings window (M7)*
- [x] After removal, the selection moves to the next row (as in the design prototype)

**E6.6 — Move storage**
*As a user, I want to move a torrent's data, so that I can reorganize disks.*
- [x] Dialog to choose a new directory, with an option to also move the existing data
- [x] Implemented as stop → move (local filesystem, or remote `execute` mv) → `d.directory.set` → recheck (optional) → restore prior state
- [x] Progress and failures appear in the torrent's log. A failure restores the original directory

**E6.7 — Set category**
- [x] Via context menu, drag onto the sidebar, or the General tab. Supports creating a new category inline. *General tab landed in M6*
- [x] Optional "move to the category's save path" when changing category

---

### M6 — Detail pane

Carried over from M5: a folder tree and recent save paths in the Add dialog (E6.1), merging trackers into a duplicate (E6.1), setting the category on the General tab (E6.7). *All three done in M6.*

**Status: done (2026-11-01)**, except the optional country flags (moved to M9). Where rtorrent has no data the UI says so: there's no in-progress chunk list, so a partial piece-map cell fades in with the share of its chunks present; peers have no choke/interest state or relevance (the Relevance column is dropped, Flags shows E/O/I/S/P/U); trackers have no message (the Message column shows failed announces); rtorrent has no LSD, so only DHT and PeX get pseudo-rows. GPUI has no text selection yet, so the info hash and save path are copied with a click instead of selected. Adding fields meant re-recording the 0.15.7 fixtures, which now cover `d.peers_max`, the flattened next-announce column, `p.is_obfuscated`/`is_preferred`/`is_unwanted`/`peer_rate` and `protocol.pex`.

#### Epic E7: Torrent details

**E7.1 — Tabs**
*As a user, I want General, Peers, Files, Trackers and Log tabs, so that I can inspect a torrent in depth.*
- [x] Tab bar as in the design (24px, accent fill when active). The selected torrent's name is right-aligned and ellipsized
- [x] Only the open tab's data is polled (§3.3 Detail). Switching tabs shows cached data instantly, then refreshes
- [x] The last open tab persists. With nothing selected the pane shows "Select a torrent"

**E7.2 — General tab**
*As a user, I want a summary of the selected torrent, so that I can see its health at a glance.*
- [x] **Piece map:** `d.bitfield` downsampled into 200 cells (a cell is "have" only when all its chunks are present; "partial" uses the warning color for in-progress chunks). Painted with one canvas draw call, not 200 elements
- [x] **Availability:** distributed copies computed from `d.chunks_seen` (min seen + fraction of chunks above min), shown as bar + 2-decimal value
- [x] **Key/values** (3 columns): Time active, Downloaded, Uploaded, Ratio, Down speed (avg), Up speed (avg), ETA, Connections (max), Seeds, Peers, Wasted, Reannounce, Pieces (count × size, have), Added, Completed, Save path, Info hash v1, Category. Fields rtorrent can't provide show `—`, and S1 documents each
- [x] **Speed chart:** 5-minute down/up lines from E2.5 with area fill under down, gridlines, legend and peak label. Redrawn at most once per second
- [x] Info hash and save path are selectable and have copy buttons. *Copy on click; GPUI has no text selection*

**E7.3 — Peers tab**
*As a user, I want to see connected peers, so that I can diagnose slow torrents.*
- [x] Columns: Address (ip:port), Conn (BT/µTP/encrypted), Client, Flags, Progress, Down, Up, Downloaded, Relevance (as in the design). *rtorrent has no µTP or relevance: Conn is BT/encrypted, and Uploaded replaces Relevance*
- [x] Flags legend in a tooltip (e.g. D/d interested/choked, U/u, E encrypted, I incoming, S snubbed). *rtorrent reports E, O, I, S, P and U only*
- [x] Sortable columns. Smooth with 500+ peers (virtualized)
- [x] Context menu: Copy address, Ban peer (`p.banned.set` where supported), Disconnect (`p.disconnect`)
- [x] Optional country flag from a bundled GeoLite-compatible DB (off by default; licensing check). *Not bundled (licences: DB-IP needs attribution, MaxMind an account); Settings → Appearance takes a DB-IP Lite or GeoLite2 Country file, and the Peers footer credits it*

**E7.4 — Files tab**
*As a user, I want to see files and set priorities, so that I only download what I need.*
- [x] Shown as a tree for multi-file torrents (collapsible folders, aggregated size and progress) and a flat list for single-file torrents
- [x] Columns: Name, Size, Progress, Priority, Remaining (as in the design)
- [x] Priority values: Skip, Normal, High (`f.priority.set` 0/1/2 + `d.update_priorities`). Bulk change via multi-select and context menu, including on folders
- [x] Skip is shown in the disabled color. Handles 10k-file torrents without lag (virtualized tree)
- [x] "Open file" / "Show in folder" for local profiles

**E7.5 — Trackers tab**
*As a user, I want to see and edit trackers, so that I can fix dead announces.*
- [x] Columns: URL, Tier, Status (Working / Updating / Not working / Disabled with colored dot), Seeds, Peers, Next announce, Message. *Message is the failed-announce count; rtorrent keeps no tracker message*
- [x] DHT, PeX and LSD pseudo-rows show global DHT state and peer-exchange status where rtorrent exposes them. *No LSD in rtorrent*
- [x] Actions: Add tracker(s) (`d.tracker.insert`), Enable/Disable (`t.is_enabled.set`), Copy URL, Force reannounce
- [x] Editing a URL is done as disable + insert, because rtorrent can't edit a tracker in place. This is documented in the UI

**E7.6 — Log tab**
*As a user, I want to see what happened to this torrent, so that I can understand errors.*
- [x] Shows E2.6 entries for the selected torrent: time, level (colored), message. Monospace, newest at the bottom, auto-scroll unless the user scrolled up
- [x] Filter by level. Copy the selection. "Show global log" toggle. *Copy takes the filtered log*

---

### M7 — Bandwidth, settings, status bar

Carried over from M5: Pause all / Resume all (E6.4), and the trash-or-delete setting in the Settings window (E6.5). *Both done in M7.*

**Status: done (2026-11-01)**, except a row-density setting (M9) and a tray icon, which GPUI can't provide on any platform yet. Findings from rtorrent 0.15.7: named throttle groups (`throttle.down`/`throttle.up`) take their KiB/s value as a *string* and only act while a global cap is set, and rtorrent refuses to change an active download's throttle, so active torrents are paused around the change; groups can't be deleted, so rstorrent reuses one per limit pair (`rst_<down>_<up>`) instead of collecting them. `dht.mode` and `protocol.encryption` have no getters (DHT is read from `dht.statistics`; encryption shows as unknown until set), and `network.port_range.set` accepts anything, so the UI validates it.

#### Epic E8: Speed limits

**E8.1 — Global limits**
*As a user, I want to cap global download and upload speed, so that torrents don't saturate my connection.*
- [x] Set via settings and via a popover on the toolbar rate readout: `throttle.global_down.max_rate.set` / `throttle.global_up.max_rate.set` (units confirmed in S1). 0 = unlimited
- [x] Current caps appear in the status bar ("no cap" / "cap 20 MiB/s"), as in the design

**E8.2 — Alternative speed limits**
*As a user, I want a one-click alternate limit profile, so that I can throttle during work hours or calls.*
- [x] The "Alt limits" toolbar toggle swaps the global caps to the configured alt values and back. It shows a pressed state with "Alt limits on"
- [x] The normal values are restored exactly when it's turned off, including if the app restarted while it was on (state is persisted, and the daemon's current values are reconciled on connect)
- [x] Optional schedule (days + time range) toggles it automatically while the app is running

**E8.3 — Per-torrent limits**
*As a user, I want to limit individual torrents, so that one big download doesn't starve the rest.*
- [x] Context menu → Speed limits… sets down/up caps per selection, via rtorrent throttle groups (`throttle.down/up` + `d.throttle_name.set`). Groups are created on demand and garbage-collected. *rtorrent can't delete groups, so one is reused per limit pair*
- [x] Optional table columns show per-torrent limits

#### Epic E9: Settings & status bar

**E9.1 — Settings window**
*As a user, I want a settings window, so that I can configure the client and the daemon.*
- [x] Sections: **Connection** (profiles, E1.6), **Downloads** (default save path, category paths, start on add, confirm removals, trash vs delete), **Bandwidth** (global + alt limits, schedule), **Queue** (E10), **Daemon** (listen port, max peers, max uploads, DHT on/off, encryption: written to rtorrent with the RPC setters; marked "applies to the running daemon only, not to rtorrent.rc"), **Polling** (intervals, back-off), **Appearance** (theme, density, columns reset), **Shortcuts** *Queue landed in M8, density in M9*
- [x] Changes validate inline and apply immediately. Daemon setters report failures inline. *Daemon setters apply 0.7 s after typing stops*
- [x] A "Generate rtorrent.rc snippet" button outputs the daemon settings as config lines to copy

**E9.2 — Status bar**
*As a user, I want key session stats in the status bar, so that I can monitor the client at a glance.*
- [x] Connection state (dot + Connected / Reconnecting / Disconnected), DHT nodes (`dht.statistics`), listen port + reachability ("open" when incoming peer connections have been seen in the last 30 minutes, otherwise "unknown"), "N of M torrents", free space on the default save path (local: `statvfs`; remote: from S1 or hidden), ↓/↑ totals with caps, session totals (`throttle.global_down.total` / `up.total`) *Incoming peers are only seen through the Peers tab, so "open" needs it to have shown one; the free-space segment is local-only*
- [x] Clicking the connection segment opens connection details. Clicking the rate segments opens the limits popover
- [x] Monospace, tabular, ellipsizes cleanly when narrow

**E9.3 — Notifications & tray**
- [x] Desktop notifications on torrent completion and on errors (each can be toggled)
- [x] Optional system tray / status icon with total rates, Pause all / Resume all, and Alt limits toggle (where the platform and GPUI support it). *Linux: a StatusNotifierItem over D-Bus (`ksni`), since GPUI has no tray API; on by default, off in Settings → Appearance*

---

### M8 — Queue

Carried over from M5: "Add to top of queue" in the Add dialog (E6.1). *Done in M8.*

**Status: done (2026-11-01)**, including (as a follow-up on 2026-11-11) the daemon-side `schedule2` snippet, `docs/rtorrent-queue.rc`. rtorrent's built-in `scheduler.simple` only pauses and resumes started torrents, so the snippet uses its own views and a sorted walk instead. The queue is off by default, because turning it on stops downloads beyond the limit. Waiting torrents are stopped and marked `rstorrent.queued=1`, which the status logic already showed as Queued; a seed limit makes waiting seeds Queued too. Torrents being checked count as running. Reordering 1,000 torrents (1,000 position writes) takes about 0.2 s against the mock.

#### Epic E10: Client-managed queue

rtorrent has no native download queue. The design has a `#` column, a Queued status and move up/down. We implement the queue in core and store positions on the daemon (`d.custom=rstorrent.qpos`) so they survive restarts and are shared between clients.

**E10.1 — Queue model**
*As a user, I want a download queue, so that only a few torrents download at once and the rest wait their turn.*
- [x] Settings: max active downloads (default 5), max active seeds (default unlimited), "don't count slow torrents" (below X KiB/s for Y min)
- [x] When an active download finishes or is paused, the next queued torrent starts (`d.start`) within 2 s
- [x] New torrents go to the bottom by default, or the top when "Add to top" is checked
- [x] Positions are dense (1..N), persisted on the daemon, and repaired on connect if there are gaps or duplicates

**E10.2 — Reordering**
*As a user, I want to change queue order, so that the important downloads go first.*
- [x] Toolbar ↑/↓ (⌘↑ / ⌘↓) move the selection by one. The context menu has Top / Bottom. Rows can be dragged within the `#`-sorted table
- [x] A multi-selection moves as a block and keeps its relative order
- [x] Reordering 1,000 torrents is a single chunked multicall and completes in ≤ 1 s locally

**E10.3 — Queue enforcement scope**
*As a user, I want to know when the queue is enforced, so that I'm not surprised when the app is closed.*
- [x] Docs and a settings hint explain that the queue is enforced only while rstorrent is running and connected
- [x] Optional: `docs/rtorrent-queue.rc` provides a `schedule2`-based snippet that enforces max-active on the daemon side using the same custom keys (stretch goal). *Every 10 s it starts waiting torrents in `rstorrent.qpos` order while fewer than `rst.queue.max` non-forced downloads run; tested on 0.15.7. It doesn't apply the seed limit or the slow-torrent rule*
- [x] "Force start" bypasses the queue for selected torrents (shown as a distinct status indicator)

---

### M9 — Hardening & release

Carried over from M5: download HTTP(S) `.torrent` URLs in the client and send them as raw data (E6.2). From M6: optional peer country flags (E7.3). From M7: a row-density setting (E9.1). *The download and the density setting are done; country flags are not (see below).*

*Follow-up (2026-11-11):* skeleton rows, Tab inside dialogs, the tray icon and peer countries (from a user-supplied database) are done too.

**Status: done (2026-11-01)**, with these left open: the 24-hour soak run (the script is ready; a 7-minute smoke showed no growth), a string catalog, the macOS bundle (a 1.1 target), and building the AppImage (the recipe is untested here, no `appimagetool`). The project also has **no license yet**, so the PKGBUILDs carry a placeholder. Found on the way: a connection cut off mid-response was reported as "not rtorrent"; it's now "stopped mid-response". `scripts/ui_perf.sh` shows NFR-2 is met when the machine is idle but marginal under heavy load once re-sorts are included; see [docs/perf/0.0.1.md](docs/perf/0.0.1.md).

#### Epic E11: Quality, performance and distribution

**E11.1 — Performance gate**
*As a maintainer, I want automated perf checks, so that regressions at scale are caught before release.*
- [x] A benchmark suite (criterion) for decode, store apply, filter, sort and search at 1k/10k/50k runs in CI against a stored baseline and fails on a > 15% regression. *The baseline was recorded on the development machine; refresh it on the CI runner class (`scripts/bench_check.py --update`)*
- [x] A scripted UI perf run (mock, 10k, 2 min of scrolling and sorting) records frame times and checks NFR-2. *`scripts/ui_perf.sh`; needs a display, so it runs locally*
- [ ] A soak test (24 h against Docker with 10k torrents) shows no memory growth > 5% after warm-up. *`scripts/soak.sh` is ready; only a 7-minute smoke has run (−1.8%)*

**E11.2 — Resilience**
- [x] Fault-injection tests (mock): timeouts, malformed XML, daemon restart mid-multicall, partial responses. The app never panics, and each case gives a user-visible error
- [x] `panic = abort` is not used. A panic hook writes a crash report to `~/.local/state/rstorrent/crash/` and shows a dialog on the next launch

**E11.3 — Accessibility & i18n readiness**
- [x] Every control is reachable by Tab in a logical order, with a visible focus ring (mkit `focus` token). *Main window and every dialog; dialogs keep Tab inside themselves, and Enter on a focused Cancel cancels*
- [x] Icon-only buttons have accessible labels. Screen-reader support depends on GPUI's accessibility status, which is tracked as a risk
- [ ] All user-facing strings go through a single catalog module (English only in 1.0). Units and dates are formatted locale-aware (binary units, KiB/MiB/GiB, as in the design). *Binary units and local-time dates are done; strings are still inline*

**E11.4 — Packaging**
*As a Linux user, I want to install rstorrent easily.*
- [ ] AUR `PKGBUILD` (`rstorrent` and `rstorrent-git`), AppImage, and a `.desktop` file with magnet/torrent MIME associations and icons. *PKGBUILDs build a working package (tested from a local tarball); the AppImage recipe hasn't been built; the license is a placeholder*
- [x] Optional systemd user unit template for rtorrent with the matching socket path, in docs
- [ ] macOS `.app` bundle (signed when possible) as a 1.1 target. *1.1*

**E11.5 — Documentation**
- [x] README: install, connecting to rtorrent (socket and HTTP examples), the required `rtorrent.rc` lines (`network.scgi.open_local`, permissions), troubleshooting
- [x] `docs/field-mapping.md`, ADRs, and a perf report for each release

---

## 7. Definition of Done (every story)

- Acceptance criteria are met and demonstrated against dockerized rtorrent 0.15 (or the mock where noted)
- Unit tests for logic. Integration tests for any new RPC method. No new clippy warnings
- No work on the UI thread that scales with torrent count (reviewed for every PR touching the view model)
- Strings, colors and spacing come from theme tokens, never hard-coded
- Keyboard-accessible, with a visible focus state
- Docs and the changelog are updated when user-facing

---

## 8. Risks

| Risk | Impact | Mitigation |
|---|---|---|
| GPUI API churn (pre-1.0) | Rework across the UI | Pin to mkit's revision. Isolate GPUI behind `rstorrent-app` only. Upgrade in dedicated PRs |
| mkit is still early (components incomplete) | Missing table/tabs/dialog pieces | Build missing components in-app with mkit tokens and upstream them to mkit |
| rtorrent single-threaded RPC stalls at scale | Daemon becomes unresponsive | Tiered polling, adaptive back-off, concurrency limit of 2, S3 benchmarks |
| JSON-RPC only in 0.15.2+ | Slower polling on 0.15.0/0.15.1 | XML-RPC remains a fully supported path with a streaming decoder. S3: JSON is 4.6× smaller and decodes about 6× faster. `load.raw*` must use XML-RPC on every version (S1 F4) |
| Some design fields lack an rtorrent source (Time active, port reachability) | Blank fields | S1 audit done: remote free space (`d.free_diskspace`) and Wasted (`d.skip.total`) are covered. Derive the rest where possible and show `—` otherwise |
| Storage errors at start are invisible over RPC (S1 F6) | Torrents that failed to open show as Paused | Tag rstorrent-initiated pauses, flag untagged inactive torrents, and optionally tail the daemon log (decide in E2.3) |
| Remote delete/move needs `execute` on the daemon | Security / data-loss risk | Path-root allow-list, refusal rules, explicit confirmation, and trash on local profiles |
| Queue is client-side only | Not enforced when the app is closed | Clear UX messaging plus an optional daemon-side `schedule2` snippet |
| rtorrent 0.16 is current upstream | Users may run 0.16 | Treat 0.16 as best-effort. Add it to the CI matrix in M9 if the method surface is compatible |

---

## 9. Open questions

- **Q1.** Checking (hash-check) isn't in the design's status list. Add a sidebar entry, or show it only as a row status under "Downloading"?
- **Q2.** Is Ratio-based auto-stop (seed until ratio X / time Y) in scope for 1.0? rtorrent has its own ratio group settings we could surface.
- **Q3.** Should categories stay ruTorrent-compatible (`d.custom1`) so ruTorrent and rstorrent can share a daemon? (Assumed yes.)
- **Q4.** Should rstorrent be able to launch and supervise a local rtorrent process (e.g. via a systemd user unit) or only connect to one that is already running? (Assumed connect-only for 1.0.)
- **Q5.** "Time active" has no direct rtorrent field. Approximate it from `d.timestamp.started`, track it client-side, or drop it?
