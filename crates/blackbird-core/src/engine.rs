//! The polling engine (plan §3.3, E2.2, E2.4, E2.7, ADR-0003).
//!
//! [`Engine::run`] is an executor-agnostic future: it connects, keeps the shared [`Store`]
//! current with tiered polling, runs user commands with optimistic updates, records speed
//! history and the event log, and reconnects with backoff. The UI holds an
//! [`EngineHandle`] and reads the store under its lock; [`Event`]s say what changed.
//!
//! | Tier | What | Interval |
//! |---|---|---|
//! | Global | rates, limits, totals, DHT, port | 1 s |
//! | Visible | slim fields of visible rows + selection, by hash | 1 s |
//! | Detail | the selected torrent's open tab | 1 s |
//! | Active | `rstorrent_active` view, refreshed by `view.filter_all` | 1 s (≤ 5k torrents), 2 s |
//! | Full | slim fields of every torrent | 5 s (< 5k), 10 s at 10k, ~n/1000 s above |
//! | Static | new torrents at once, everything every 10 min | 600 s |
//! | Swarm | tracker scrape + health for every torrent (spike F10) | 60 s |

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
#[path = "schedule_tick.rs"]
mod schedule_tick;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use async_channel::{Receiver, Sender, TryRecvError};
use futures_lite::future;
use rtorrent_rpc::cmd::{self, DownloadField, FromRow, view};
use rtorrent_rpc::rows::Cell;
use rtorrent_rpc::{Call, Client, Error as RpcError, Value};

use crate::InfoHash;
use crate::connect::{ConnectionReport, connect};
use crate::history::History;
use crate::log::{Entry, Level, Log, unix_now};
use crate::profile::Profile;
use crate::rows::{FileRow, PeerRow, SlimRow, StaticRow, SwarmRow, TrackerRow};
use crate::status::Status;
use crate::store::{Changed, RowId, Scope, Store, StoreDelta, flag};

/// The daemon-side view behind the Active tier (ADR-0003).
pub const ACTIVE_VIEW: &str = "rstorrent_active";
/// Its filter, in the `cmd=` syntax RPC requires (spike S2).
pub const ACTIVE_FILTER: &str = "or={d.up.rate=,d.down.rate=,d.hashing=}";
/// Default largest batch of commands sent in one multicall (E2.4; `EngineConfig::batch`).
pub const COMMAND_CHUNK: usize = 500;

#[derive(Debug, Clone)]
pub struct EngineConfig {
    /// `None` picks by torrent count (1 s up to 5k, then 2 s).
    pub active_interval: Option<Duration>,
    /// `None` picks by torrent count (5 s below 5k, 10 s at 10k, ~n/1000 s above).
    pub full_interval: Option<Duration>,
    pub static_interval: Duration,
    pub swarm_interval: Duration,
    pub global_interval: Duration,
    pub visible_interval: Duration,
    pub detail_interval: Duration,
    /// While the window is hidden only Global and Active run, this often.
    pub hidden_interval: Duration,
    /// A server in the background (E25.1): Global and Active this often, nothing per row.
    pub background_interval: Duration,
    /// ...and the full list this often.
    pub background_full_interval: Duration,
    /// Share of wall time RPC may take before Full/Swarm back off (NFR-7).
    pub busy_budget: f64,
    pub reconnect_max: Duration,
    pub timeout: Duration,
    /// Also append the event log to this file.
    pub log_file: Option<PathBuf>,
    /// Largest batch of commands sent in one multicall.
    pub batch: usize,
}

impl Default for EngineConfig {
    fn default() -> Self {
        EngineConfig {
            active_interval: None,
            full_interval: None,
            static_interval: Duration::from_secs(600),
            swarm_interval: Duration::from_secs(60),
            global_interval: Duration::from_secs(1),
            visible_interval: Duration::from_secs(1),
            detail_interval: Duration::from_secs(1),
            batch: COMMAND_CHUNK,
            hidden_interval: Duration::from_secs(5),
            background_interval: Duration::from_secs(10),
            background_full_interval: Duration::from_secs(120),
            busy_budget: 0.10,
            reconnect_max: Duration::from_secs(30),
            timeout: Duration::from_secs(10),
            log_file: None,
        }
    }
}

impl EngineConfig {
    pub fn active_interval_for(&self, torrents: usize) -> Duration {
        self.active_interval.unwrap_or(if torrents <= 5_000 {
            Duration::from_secs(1)
        } else {
            Duration::from_secs(2)
        })
    }

    pub fn full_interval_for(&self, torrents: usize) -> Duration {
        self.full_interval.unwrap_or(if torrents < 5_000 {
            Duration::from_secs(5)
        } else {
            Duration::from_secs((torrents as u64 / 1_000).max(10))
        })
    }
}

/// The detail pane tab whose data is polled.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DetailTab {
    #[default]
    General,
    Peers,
    Files,
    Trackers,
    Log,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum QueueOwnership {
    #[default]
    None,
    This,
    Other,
}

#[derive(Debug, Default)]
struct Inputs {
    visible: Vec<InfoHash>,
    selected: Option<InfoHash>,
    tab: DetailTab,
    hidden: bool,
    /// Another server is in front (E25.1): poll only for the source list and notifications.
    background: bool,
    /// Brought to the front: refresh everything once.
    resync: bool,
    /// The client-managed queue (E10); `None` when off.
    queue: Option<crate::queue::QueueConfig>,
    schedule: Option<crate::transfer_schedule::TransferSchedule>,
    queue_ownership: QueueOwnership,
    support_events: bool,
    activity: bool,
}

/// What a command does to its targets.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Start stopped torrents and resume paused ones.
    Start,
    /// Pause (open, inactive), tagged as a Blackbird pause (spike F6).
    Pause,
    /// Stop and close.
    Stop,
    Recheck,
    Reannounce,
    /// Remove from rtorrent; data stays on disk.
    Remove,
    SetCategory(String),
    /// Add a torrent (targets ignored).
    Add(AddRequest),
    /// Point torrents at a new save directory (`exact` uses `d.directory_base.set`, which
    /// doesn't append the name for multi-file torrents). Stopped first, restarted after.
    SetDirectory {
        dir: String,
        exact: bool,
    },
    /// Delete paths on the daemon's machine (remove-with-data on remote profiles). Each path
    /// must be absolute, free of `..`, and not `/`; callers check it against the profile's
    /// download roots first.
    DeleteRemote(Vec<String>),
    /// Move a path into a directory on the daemon's machine (move storage, remote profiles).
    MoveRemote {
        from: String,
        to_dir: String,
    },
    /// Move storage (E6.6): per torrent stop → move the data → `d.directory.set` →
    /// recheck (optional) → restore the prior state. A failure moves the data back and
    /// restores the original directory.
    Move {
        to_dir: String,
        data: MoveData,
        recheck: bool,
    },
    /// Files tab (E7.4): set file priorities by index, then `d.update_priorities`.
    FilePriorities(Vec<(usize, rtorrent_rpc::cmd::FilePriority)>),
    /// Peers tab (E7.3): ban (and disconnect) or just disconnect peers by `p.id`.
    BanPeers(Vec<String>),
    DisconnectPeers(Vec<String>),
    /// Trackers tab (E7.5): enable or disable trackers by index.
    EnableTrackers(Vec<usize>, bool),
    /// Trackers tab: add trackers, each `(tier, url)`.
    AddTrackers(Vec<(i64, String)>),
    /// Move the targets in the queue (E10.2).
    QueueMove(crate::queue::QueueMove),
    /// Force start (bypass the queue) or return to it (E10.3).
    ForceStart(bool),
    /// Global caps in bytes/s; 0 is unlimited (E8.1).
    SetGlobalLimits {
        down: u64,
        up: u64,
    },
    /// Per-torrent caps in KiB/s through a throttle group; both 0 removes the limit (E8.3).
    SetTorrentLimits {
        down_kib: u64,
        up_kib: u64,
    },
    /// One daemon setter, e.g. `("throttle.max_peers.normal.set", [100])` (E9.1).
    SetDaemon(String, Vec<Value>),
    /// Read [`DaemonSettings`]; answered with [`Event::Daemon`].
    ReadDaemon,
    InspectSupportHooks,
    /// Turn rtorrent's seeding ratio group on or off (E26.2).
    SetSeedingRatio(bool),
    /// Install the move-on-complete rule and set its template; empty moves nothing (E26.1).
    SetMoveTemplate(String),
}

/// How `Action::Move` treats existing data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveData {
    /// Only point rtorrent at the new directory.
    Keep,
    /// Move it here (the daemon shares this machine's filesystem).
    Local,
    /// Move it on the daemon's machine with `execute`.
    Remote,
}

/// What to add and how (plan E6.1, E6.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddRequest {
    pub source: AddSource,
    pub start: bool,
    pub options: Vec<rtorrent_rpc::cmd::LoadOption>,
    /// Per-file priorities in torrent order; empty means all normal.
    pub priorities: Vec<rtorrent_rpc::cmd::FilePriority>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddSource {
    /// `.torrent` bytes and their info-hash.
    Torrent { bytes: Vec<u8>, hash: InfoHash },
    /// A magnet link or URL rtorrent fetches itself.
    Uri { uri: String, hash: Option<InfoHash> },
}

/// The throttle group for per-torrent caps (KiB/s); "" when unlimited.
pub fn throttle_group(down_kib: u64, up_kib: u64) -> String {
    if down_kib == 0 && up_kib == 0 {
        String::new()
    } else {
        format!("rst_{down_kib}_{up_kib}")
    }
}

/// Parse a group name back into (down, up) KiB/s.
pub fn parse_throttle_group(name: &str) -> Option<(u64, u64)> {
    let mut parts = name.strip_prefix("rst_")?.split('_');
    let down = parts.next()?.parse().ok()?;
    let up = parts.next()?.parse().ok()?;
    parts.next().is_none().then_some((down, up))
}

/// The calls for a detail-pane action on one torrent (the first target).
fn detail_calls(action: &Action, targets: &[InfoHash]) -> Result<Vec<Call>, String> {
    let Some(hash) = targets.first() else {
        return Err("no torrent selected".into());
    };
    let h = hash.to_string();
    Ok(match action {
        Action::FilePriorities(p) => {
            let mut calls: Vec<Call> = p
                .iter()
                .map(|(i, pr)| cmd::f::priority_set(&h, *i, *pr))
                .collect();
            calls.push(cmd::d::update_priorities(&h));
            calls
        }
        Action::BanPeers(ids) => ids
            .iter()
            .flat_map(|id| [cmd::p::banned_set(&h, id, true), cmd::p::disconnect(&h, id)])
            .collect(),
        Action::DisconnectPeers(ids) => ids.iter().map(|id| cmd::p::disconnect(&h, id)).collect(),
        Action::EnableTrackers(ix, on) => ix
            .iter()
            .map(|i| cmd::t::is_enabled_set(&h, *i, *on))
            .collect(),
        Action::AddTrackers(urls) => {
            if let Some((_, bad)) = urls.iter().find(|(_, u)| {
                !(u.starts_with("http://") || u.starts_with("https://") || u.starts_with("udp://"))
            }) {
                return Err(format!("not a tracker URL: {bad}"));
            }
            urls.iter()
                .map(|(tier, u)| cmd::d::tracker_insert(&h, *tier, u))
                .collect()
        }
        _ => unreachable!("not a detail action"),
    })
}

fn detail_verb(action: &Action) -> &'static str {
    match action {
        Action::FilePriorities(_) => "Setting priorities",
        Action::BanPeers(_) => "Ban",
        Action::DisconnectPeers(_) => "Disconnect",
        Action::EnableTrackers(_, true) => "Enabling trackers",
        Action::EnableTrackers(_, false) => "Disabling trackers",
        _ => "Adding trackers",
    }
}

struct MoveJob {
    hash: InfoHash,
    old_dir: String,
    path: Option<String>,
    started: bool,
}

/// Refuse obviously dangerous paths for daemon-side deletes and moves.
pub fn safe_remote_path(p: &str) -> bool {
    let p = p.trim();
    p.starts_with('/')
        && p.len() > 1
        && !p.split('/').any(|c| c == "..")
        && p != "/home"
        && !p.ends_with("/.")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectionState {
    Connecting,
    Connected(ConnectionReport),
    Reconnecting {
        attempt: u32,
        retry_in: Duration,
        error: String,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GlobalStats {
    pub down_rate: u64,
    pub up_rate: u64,
    pub down_limit: u64,
    pub up_limit: u64,
    pub down_total: u64,
    pub up_total: u64,
    pub listen_port: i64,
    pub dht_nodes: Option<i64>,
    /// `protocol.pex`; `None` if the daemon didn't say.
    pub pex: Option<bool>,
    /// `directory.default`.
    pub default_dir: String,
}

/// Daemon settings the Settings window edits (E9.1). rtorrent 0.15 has no getter for the
/// DHT mode (read from `dht.statistics`) or encryption (write-only).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DaemonSettings {
    pub port_range: String,
    pub port_random: bool,
    pub max_peers: i64,
    pub max_peers_seed: i64,
    pub max_uploads: i64,
    pub max_uploads_global: i64,
    pub max_downloads_global: i64,
    /// "on" / "disable" / … from `dht.statistics`.
    pub dht: String,
    pub pex: bool,
    pub default_dir: String,
    /// rtorrent's seeding ratio group (docs/spec/automation.md): on or off,
    /// minimum and maximum ratio in percent, upload threshold in bytes.
    pub ratio_enabled: bool,
    pub ratio_min: i64,
    pub ratio_max: i64,
    pub ratio_upload: i64,
    /// Where rtorrent moves finished downloads (`{label}` allowed); empty for nowhere
    /// (plan E26.1, `docs/spec/automation.md`).
    pub move_completed: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Detail {
    General(crate::detail::GeneralDetail),
    Peers(InfoHash, Vec<PeerRow>),
    Files(InfoHash, Vec<FileRow>),
    Trackers(InfoHash, Vec<TrackerRow>),
}

/// Polling health, emitted about once a second.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PollStats {
    /// Share of the last 10 s spent waiting on RPC.
    pub busy: f64,
    pub torrents: usize,
    pub active_interval: Duration,
    pub full_interval: Duration,
    /// 0 = normal; each level doubles the Full and Swarm intervals.
    pub backoff_level: u32,
    /// The fastest RPC in the last 10 s (the small global poll), close to the round trip.
    pub latency: Option<Duration>,
}

#[derive(Debug, Clone)]
pub enum Event {
    Connection(ConnectionState),
    /// The store changed; it has already been updated.
    Delta(StoreDelta),
    Global(GlobalStats),
    Detail(Detail),
    CommandDone {
        id: u64,
        error: Option<String>,
    },
    Stats(PollStats),
    Activity(crate::activity::Sample),
    /// Answer to [`Action::ReadDaemon`].
    Daemon(DaemonSettings),
    SupportLog {
        entry: Entry,
        daemon: bool,
    },
    SupportHooks {
        id: u64,
        count: Option<u8>,
    },
}

/// Shared with the UI. Dropping every handle stops the engine.
#[derive(Clone)]
pub struct EngineHandle {
    pub store: Arc<RwLock<Store>>,
    pub history: Arc<Mutex<History>>,
    pub log: Arc<Mutex<Log>>,
    inputs: Arc<Mutex<Inputs>>,
    commands: Sender<(u64, Action, Vec<InfoHash>)>,
    wake: Sender<()>,
    next_id: Arc<AtomicU64>,
}

impl EngineHandle {
    /// Rows on screen (polled every second even when idle). Capped at 200.
    pub fn set_visible(&self, hashes: Vec<InfoHash>) {
        self.inputs.lock().unwrap().visible = hashes;
    }

    /// Turn the queue on (with these limits) or off. Turning it off starts what was waiting.
    pub fn set_queue(&self, queue: Option<crate::queue::QueueConfig>) {
        self.inputs.lock().unwrap().queue = queue;
        let _ = self.wake.try_send(());
    }

    /// The desktop operator journal subscribes explicitly; CLI engines don't.
    pub fn enable_support_events(&self) {
        self.inputs.lock().unwrap().support_events = true;
    }

    pub fn enable_activity(&self) {
        self.inputs.lock().unwrap().activity = true;
        let _ = self.wake.try_send(());
    }

    pub fn queue_ownership(&self) -> QueueOwnership {
        self.inputs.lock().unwrap().queue_ownership
    }

    pub fn set_transfer_schedule(
        &self,
        schedule: Option<crate::transfer_schedule::TransferSchedule>,
    ) {
        self.inputs.lock().unwrap().schedule = schedule;
        let _ = self.wake.try_send(());
    }

    pub fn set_selected(&self, hash: Option<InfoHash>, tab: DetailTab) {
        let mut i = self.inputs.lock().unwrap();
        let changed = i.selected != hash || i.tab != tab;
        i.selected = hash;
        i.tab = tab;
        drop(i);
        if changed {
            let _ = self.wake.try_send(());
        }
    }

    /// The window is minimized or hidden: poll only what the status bar needs.
    pub fn set_hidden(&self, hidden: bool) {
        self.inputs.lock().unwrap().hidden = hidden;
        let _ = self.wake.try_send(());
    }

    /// Another server's view is in front (E25.1): poll Global and Active only, slowly, so
    /// the source list and notifications stay current. Bringing it back refreshes it fully.
    pub fn set_background(&self, background: bool) {
        let mut i = self.inputs.lock().unwrap();
        if i.background && !background {
            i.resync = true;
        }
        i.background = background;
        drop(i);
        let _ = self.wake.try_send(());
    }

    /// Queue a command; returns its id (reported back in [`Event::CommandDone`]).
    pub fn send(&self, action: Action, targets: Vec<InfoHash>) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let _ = self.commands.try_send((id, action, targets));
        id
    }

    /// Poll everything now (e.g. after the user asked to refresh).
    pub fn refresh(&self) {
        let _ = self.wake.try_send(());
    }
}

pub struct Engine {
    profile: Profile,
    password: Option<String>,
    config: EngineConfig,
    store: Arc<RwLock<Store>>,
    history: Arc<Mutex<History>>,
    log: Arc<Mutex<Log>>,
    inputs: Arc<Mutex<Inputs>>,
    commands: Receiver<(u64, Action, Vec<InfoHash>)>,
    wake: Receiver<()>,
    events: Sender<Event>,
    rpc_times: VecDeque<(Instant, Duration)>,
    backoff_level: u32,
    over_budget_since: Option<Instant>,
    pending: StoreDelta,
    support_pending: Vec<(Entry, bool)>,
    pub(crate) activity_process: String,
    pub(crate) activity_try_marker: bool,
    activity_dirty: bool,
    reconcile: Vec<InfoHash>,
    /// Reconnected: re-fetch everything, static fields included.
    full_refresh: bool,
    /// Run the Full tier on the next turn.
    full_soon: bool,
    /// The daemon accepted the `rstorrent_active` view; without it the Full tier alone
    /// keeps rates current.
    active_view: bool,
    /// Poll kinds that already logged a (non-transport) failure this session.
    warned: HashSet<&'static str>,
    /// Queue positions are dense and unique (re-checked after adds, removes and reconnects).
    queue_repaired: bool,
    /// When each running torrent dropped below the queue's slow threshold.
    slow_since: HashMap<InfoHash, Instant>,
    /// The queue was on last tick (turning it off releases waiting torrents).
    queue_was_on: bool,
    queue_lease: crate::queue_lease::Lease,
    queue_starting: HashSet<InfoHash>,
    queue_needs_fresh: bool,
    schedule_check: Option<(Instant, crate::transfer_schedule::Mode)>,
}

/// Create an engine for `profile`. Spawn [`Engine::run`] on any executor.
pub fn engine(
    profile: Profile,
    password: Option<String>,
    config: EngineConfig,
) -> (Engine, EngineHandle, Receiver<Event>) {
    let store = Arc::new(RwLock::new(Store::default()));
    let history = Arc::new(Mutex::new(History::default()));
    let log = Arc::new(Mutex::new(Log::new(200, 10_000, config.log_file.clone())));
    let inputs = Arc::new(Mutex::new(Inputs::default()));
    let (cmd_tx, cmd_rx) = async_channel::bounded(1024);
    let (wake_tx, wake_rx) = async_channel::bounded(1);
    let (ev_tx, ev_rx) = async_channel::unbounded();
    let handle = EngineHandle {
        store: store.clone(),
        history: history.clone(),
        log: log.clone(),
        inputs: inputs.clone(),
        commands: cmd_tx,
        wake: wake_tx,
        next_id: Arc::new(AtomicU64::new(1)),
    };
    let engine = Engine {
        profile,
        password,
        config,
        store,
        history,
        log,
        inputs,
        commands: cmd_rx,
        wake: wake_rx,
        events: ev_tx,
        rpc_times: VecDeque::new(),
        backoff_level: 0,
        over_budget_since: None,
        pending: StoreDelta::default(),
        support_pending: Vec::new(),
        activity_process: String::new(),
        activity_try_marker: true,
        activity_dirty: false,
        reconcile: Vec::new(),
        full_refresh: true,
        full_soon: false,
        active_view: false,
        warned: HashSet::new(),
        queue_repaired: false,
        slow_since: HashMap::new(),
        queue_was_on: false,
        queue_lease: crate::queue_lease::Lease::default(),
        queue_starting: HashSet::new(),
        queue_needs_fresh: false,
        schedule_check: None,
    };
    (engine, handle, ev_rx)
}

/// Errors that end a session (the connection is gone) vs. ones a poll can shrug off.
fn is_transport(e: &RpcError) -> bool {
    matches!(
        e,
        RpcError::Io(_)
            | RpcError::Timeout(_)
            | RpcError::Scgi(_)
            | RpcError::Http(_)
            | RpcError::Tls(_)
            | RpcError::Status(_)
            | RpcError::Ssh(_)
    )
}

enum Wakeup {
    Timer,
    Wake,
    Command(u64, Action, Vec<InfoHash>),
    Closed,
}

impl Engine {
    /// Run until every [`EngineHandle`] is dropped.
    pub async fn run(mut self) {
        let mut attempt = 0u32;
        loop {
            if self.commands.is_closed() {
                return;
            }
            self.emit(Event::Connection(ConnectionState::Connecting));
            let error =
                match connect(&self.profile, self.password.as_deref(), self.config.timeout).await {
                    Ok((client, report)) => {
                        attempt = 0;
                        self.note(
                            None,
                            Level::Info,
                            format!(
                                "Connected to rtorrent {} over {:?}",
                                report.client_version, report.protocol
                            ),
                        );
                        self.emit(Event::Connection(ConnectionState::Connected(report)));
                        match self.session(&client).await {
                            Ok(()) => {
                                let _ = self.queue_lease.release(&client).await;
                                return;
                            }
                            Err(e) => e.to_string(),
                        }
                    }
                    Err(e) => e.to_string(),
                };
            attempt += 1;
            let retry_in =
                Duration::from_secs(1u64 << (attempt - 1).min(5)).min(self.config.reconnect_max);
            self.note(
                None,
                Level::Warn,
                format!(
                    "Connection lost: {error}; retrying in {}s",
                    retry_in.as_secs()
                ),
            );
            self.emit(Event::Connection(ConnectionState::Reconnecting {
                attempt,
                retry_in,
                error,
            }));
            self.full_refresh = true;
            // Wait, but stop promptly if the handles go away.
            let stopped = future::or(
                async {
                    async_io::Timer::after(retry_in).await;
                    false
                },
                async {
                    while self.wake.recv().await.is_ok() {}
                    true
                },
            )
            .await;
            if stopped && self.commands.is_closed() {
                return;
            }
        }
    }

    pub(crate) fn emit(&self, e: Event) {
        let _ = self.events.try_send(e);
    }

    fn note(&self, torrent: Option<InfoHash>, level: Level, message: String) {
        let entry = Entry {
            time: unix_now(),
            level,
            torrent,
            message,
        };
        self.log.lock().unwrap().push(entry.clone());
        if (level != Level::Info || torrent.is_none() || entry.message.starts_with("Moved to "))
            && self.inputs.lock().unwrap().support_events
        {
            self.emit(Event::SupportLog {
                entry,
                daemon: false,
            });
        }
    }

    fn torrents(&self) -> usize {
        self.store.read().unwrap().len()
    }

    /// Time one RPC for the busy budget.
    pub(crate) async fn timed<T>(
        &mut self,
        f: impl std::future::Future<Output = Result<T, RpcError>>,
    ) -> Result<T, RpcError> {
        let start = Instant::now();
        let r = f.await;
        self.rpc_times.push_back((start, start.elapsed()));
        r
    }

    fn busy(&mut self, now: Instant) -> f64 {
        let window = Duration::from_secs(10);
        while self
            .rpc_times
            .front()
            .is_some_and(|(t, _)| now.duration_since(*t) > window)
        {
            self.rpc_times.pop_front();
        }
        self.rpc_times
            .iter()
            .map(|(_, d)| d.as_secs_f64())
            .sum::<f64>()
            / window.as_secs_f64()
    }

    /// Back off Full/Swarm after 10 s over budget; recover when well under (NFR-7).
    fn adapt(&mut self, now: Instant) {
        let busy = self.busy(now);
        if busy > self.config.busy_budget {
            let since = *self.over_budget_since.get_or_insert(now);
            if now.duration_since(since) >= Duration::from_secs(10) && self.backoff_level < 3 {
                self.backoff_level += 1;
                self.over_budget_since = Some(now);
                tracing::info!(
                    busy,
                    level = self.backoff_level,
                    "RPC over budget, backing off"
                );
            }
        } else {
            self.over_budget_since = None;
            if busy < self.config.busy_budget / 2.0 && self.backoff_level > 0 {
                self.backoff_level -= 1;
            }
        }
    }

    fn backoff(&self, d: Duration) -> Duration {
        d * (1 << self.backoff_level)
    }

    /// A poll failed: transport errors end the session, anything else is logged once per
    /// kind of poll and skipped (the next round tries again).
    fn soft(&mut self, what: &'static str, r: Result<(), RpcError>) -> Result<(), RpcError> {
        match r {
            Err(e) if is_transport(&e) => Err(e),
            Err(e) => {
                if self.warned.insert(what) {
                    tracing::warn!("{what} poll failed: {e}");
                    self.note(None, Level::Warn, format!("{what} poll failed: {e}"));
                }
                Ok(())
            }
            Ok(()) => Ok(()),
        }
    }

    async fn session(&mut self, client: &Client) -> Result<(), RpcError> {
        self.warned.clear();
        self.queue_repaired = false;
        self.schedule_check = None;
        self.queue_lease.reset();
        // The active view isn't persistent; create it on every connect (ADR-0003).
        let _ = client.run(&view::add(ACTIVE_VIEW)).await;
        self.active_view = match client.run(&view::filter(ACTIVE_VIEW, ACTIVE_FILTER)).await {
            Ok(_) => true,
            Err(e) if is_transport(&e) => return Err(e),
            Err(e) => {
                self.note(
                    None,
                    Level::Warn,
                    format!("No {ACTIVE_VIEW} view ({e}); rates refresh with the full poll only"),
                );
                false
            }
        };
        let start = Instant::now();
        let mut due_global = start;
        let mut due_visible = start;
        let mut due_detail = start;
        let mut due_active = start;
        let mut due_full = start;
        let mut due_static = start + self.config.static_interval;
        let mut due_swarm = start;
        let activity = self.inputs.lock().unwrap().activity;
        let mut due_activity = start;
        let mut earliest_activity = start;
        self.activity_process = format!(
            "connection:{}:{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        self.activity_dirty = false;
        self.activity_try_marker = true;
        let mut due_tick = start + Duration::from_secs(1);
        loop {
            // Commands first: the user is waiting on them.
            loop {
                match self.commands.try_recv() {
                    Ok((id, action, targets)) => self.execute(client, id, action, targets).await?,
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Closed) => return Ok(()),
                }
            }
            let now = Instant::now();
            let (hidden, background, visible, selected, tab, queue) = {
                let mut i = self.inputs.lock().unwrap();
                if std::mem::take(&mut i.resync) {
                    // Back in front: catch up now rather than at the slow timers.
                    self.full_soon = true;
                    due_global = now;
                    due_active = now;
                    due_visible = now;
                    due_detail = now;
                    due_swarm = now;
                }
                (
                    i.hidden || i.background,
                    i.background,
                    i.visible.clone(),
                    i.selected,
                    i.tab,
                    i.queue,
                )
            };
            let n = self.torrents();
            let slow = if background {
                self.config.background_interval
            } else {
                self.config.hidden_interval
            };
            let active_every = if hidden {
                slow
            } else {
                self.config.active_interval_for(n)
            };
            let full_every = if background {
                self.config.background_full_interval
            } else {
                self.backoff(self.config.full_interval_for(n))
            };

            if self.full_refresh || self.full_soon || now >= due_full {
                self.full_soon = false;
                let r = self.poll_full(client, now).await;
                self.soft("full", r)?;
                due_full = now + full_every;
                if self.full_refresh {
                    // After (re)connecting: everything's static fields and swarm data.
                    let r = self.poll_static(client, true, now).await;
                    self.soft("static", r)?;
                    due_static = now + self.config.static_interval;
                    due_swarm = now;
                    self.full_refresh = false;
                } else if !self.store.read().unwrap().needs_static().is_empty() {
                    let r = self.poll_static(client, false, now).await;
                    self.soft("static", r)?;
                }
            }
            if now >= due_global {
                let r = self.poll_global(client).await;
                self.soft("global", r)?;
                due_global = now
                    + if hidden {
                        slow
                    } else {
                        self.config.global_interval
                    };
            }
            if self.active_view && now >= due_active {
                let r = self.poll_active(client, now).await;
                self.soft("active", r)?;
                due_active = now + active_every;
            }
            if !hidden && (now >= due_visible || !self.reconcile.is_empty()) {
                let mut hashes: Vec<InfoHash> = std::mem::take(&mut self.reconcile);
                if now >= due_visible {
                    hashes.extend(visible.iter().take(200).copied());
                    hashes.extend(selected);
                    due_visible = now + self.config.visible_interval;
                }
                let r = self.poll_subset(client, hashes, now).await;
                self.soft("visible", r)?;
            }
            if !hidden && now >= due_detail {
                if let Some(hash) = selected {
                    let r = self.poll_detail(client, hash, tab).await;
                    self.soft("detail", r)?;
                }
                due_detail = now + self.config.detail_interval;
            }
            if now >= due_static {
                let r = self.poll_static(client, true, now).await;
                self.soft("static", r)?;
                due_static = now + self.config.static_interval;
            }
            if !hidden && now >= due_swarm {
                let r = self.poll_swarm(client, now).await;
                self.soft("swarm", r)?;
                due_swarm = now + self.backoff(self.config.swarm_interval);
            }
            if now >= due_tick {
                // Learn any existing queue owner before releasing schedule holds.
                if self.inputs.lock().unwrap().schedule.is_some() {
                    let result = self
                        .queue_lease
                        .refresh(client, queue.is_some() || self.queue_was_on, now)
                        .await;
                    self.soft("queue lease", result)?;
                }
                let r = self.run_transfer_schedule(client, now).await;
                self.soft("transfer schedule", r)?;
                let r = self.run_queue(client, queue, now).await;
                self.soft("queue", r)?;
                let d = self.store.write().unwrap().tick(now);
                self.absorb(d);
                self.record_history();
                self.adapt(now);
                let stats = PollStats {
                    busy: self.busy(now),
                    torrents: self.torrents(),
                    active_interval: active_every,
                    full_interval: self.backoff(self.config.full_interval_for(n)),
                    backoff_level: self.backoff_level,
                    latency: self.rpc_times.iter().map(|(_, d)| *d).min(),
                };
                self.emit(Event::Stats(stats));
                due_tick = now + Duration::from_secs(1);
            }
            self.flush();

            if activity && (now >= due_activity || self.activity_dirty && now >= earliest_activity)
            {
                self.activity_dirty = false;
                let result = self.poll_activity(client).await;
                self.soft("activity", result)?;
                due_activity = now + Duration::from_secs(30);
                earliest_activity = now + Duration::from_secs(2);
            }
            let mut next = due_tick.min(due_global).min(due_full).min(due_static);
            if activity {
                next = next.min(if self.activity_dirty {
                    earliest_activity
                } else {
                    due_activity
                });
            }
            if self.active_view {
                next = next.min(due_active);
            }
            if !hidden {
                next = next.min(due_visible).min(due_detail).min(due_swarm);
            }
            let wait = next.saturating_duration_since(Instant::now());
            match self.wait(wait).await {
                Wakeup::Timer => {}
                Wakeup::Wake => {
                    // Selection/visibility changed: poll those now.
                    due_visible = Instant::now();
                    due_detail = Instant::now();
                }
                Wakeup::Command(id, action, targets) => {
                    self.execute(client, id, action, targets).await?;
                    // Show the effect in the detail pane right away.
                    due_detail = Instant::now();
                }
                Wakeup::Closed => return Ok(()),
            }
        }
    }

    async fn wait(&self, d: Duration) -> Wakeup {
        future::or(
            future::or(
                async {
                    async_io::Timer::after(d).await;
                    Wakeup::Timer
                },
                async {
                    match self.commands.recv().await {
                        Ok((id, a, t)) => Wakeup::Command(id, a, t),
                        Err(_) => Wakeup::Closed,
                    }
                },
            ),
            async {
                match self.wake.recv().await {
                    Ok(()) => Wakeup::Wake,
                    Err(_) => future::pending().await,
                }
            },
        )
        .await
    }

    fn absorb(&mut self, d: StoreDelta) {
        if d.is_empty() {
            return;
        }
        if !d.added.is_empty()
            || !d.removed.is_empty()
            || d.transitions.iter().any(|(_, from, to)| {
                from != to && matches!(to, Status::Completed | Status::Seeding)
            })
        {
            self.activity_dirty = true;
        }
        self.log_delta(&d);
        self.pending.merge(d);
    }

    fn flush(&mut self) {
        if !self.pending.is_empty() {
            let d = std::mem::take(&mut self.pending);
            self.emit(Event::Delta(d));
        }
        for (entry, daemon) in std::mem::take(&mut self.support_pending) {
            self.emit(Event::SupportLog { entry, daemon });
        }
    }

    /// Event log entries for what a poll revealed (E2.6).
    fn log_delta(&mut self, d: &StoreDelta) {
        let store = self.store.read().unwrap();
        let mut log = self.log.lock().unwrap();
        let now = unix_now();
        let enabled = self.inputs.lock().unwrap().support_events;
        let support = &mut self.support_pending;
        let mut push =
            |torrent: Option<InfoHash>, level, message: String, from_daemon: Option<bool>| {
                let entry = Entry {
                    time: now,
                    level,
                    torrent,
                    message,
                };
                if enabled && let Some(daemon) = from_daemon {
                    support.push((entry.clone(), daemon));
                }
                log.push(entry);
            };
        for (_, hash) in &d.removed {
            push(
                Some(*hash),
                Level::Info,
                "Removed from rtorrent".into(),
                None,
            );
        }
        for &(id, from, to) in &d.transitions {
            if !store.is_alive(id) {
                continue;
            }
            let c = store.cold(id);
            let (level, msg) = match (from, to) {
                (Status::Downloading | Status::Stalled, Status::Seeding | Status::Completed) => {
                    (Level::Info, "Download finished".to_owned())
                }
                (_, Status::Errored) => (
                    Level::Error,
                    format!(
                        "Error: {}",
                        if c.message.is_empty() {
                            "all trackers failing"
                        } else {
                            &c.message
                        }
                    ),
                ),
                (_, Status::Checking) => (Level::Info, "Hash check started".to_owned()),
                (Status::Checking, to) => {
                    (Level::Info, format!("Hash check finished: {}", to.label()))
                }
                (_, Status::Stalled) => (Level::Warn, "Stalled: no data for 60 s".to_owned()),
                (_, to) => (Level::Info, format!("State: {}", to.label())),
            };
            push(
                Some(c.hash),
                level,
                msg,
                (to == Status::Errored).then_some(false),
            );
        }
        for &(id, ch) in &d.changed {
            if ch.contains(Changed::MESSAGE) && store.is_alive(id) {
                let c = store.cold(id);
                if !c.message.is_empty() {
                    let level = match crate::status::classify_message(&c.message) {
                        crate::status::MessageClass::Error => Level::Error,
                        _ => Level::Warn,
                    };
                    push(Some(c.hash), level, c.message.to_string(), Some(true));
                }
            }
        }
    }

    fn record_history(&self) {
        let store = self.store.read().unwrap();
        let counts = store.counts();
        let active: Vec<(InfoHash, u64, u64)> = store
            .ids()
            .filter_map(|id| {
                let h = store.hot(id);
                (h.down_rate > 0 || h.up_rate > 0)
                    .then(|| (store.cold(id).hash, h.down_rate, h.up_rate))
            })
            .collect();
        self.history
            .lock()
            .unwrap()
            .record((counts.down_rate, counts.up_rate), active);
    }

    async fn rows<T: FromRow<Field = DownloadField>>(
        &mut self,
        client: &Client,
        view: &str,
    ) -> Result<Vec<T>, RpcError> {
        self.timed(client.downloads::<T>(view)).await
    }

    async fn poll_full(&mut self, client: &Client, now: Instant) -> Result<(), RpcError> {
        let rows: Vec<SlimRow> = self.rows(client, "main").await?;
        let d = self
            .store
            .write()
            .unwrap()
            .apply_slim(rows, Scope::All, now);
        if !d.added.is_empty() {
            let store = self.store.read().unwrap();
            let names: Vec<InfoHash> = d.added.iter().map(|id| store.cold(*id).hash).collect();
            drop(store);
            if !self.full_refresh {
                for h in names {
                    self.note(Some(h), Level::Info, "Added".into());
                }
            }
        }
        self.absorb(d);
        Ok(())
    }

    async fn poll_active(&mut self, client: &Client, now: Instant) -> Result<(), RpcError> {
        self.timed(client.run(&view::filter_all(ACTIVE_VIEW)))
            .await?;
        let rows: Vec<SlimRow> = self.rows(client, ACTIVE_VIEW).await?;
        let d = self
            .store
            .write()
            .unwrap()
            .apply_slim(rows, Scope::Active, now);
        self.absorb(d);
        Ok(())
    }

    async fn poll_static(
        &mut self,
        client: &Client,
        all: bool,
        now: Instant,
    ) -> Result<(), RpcError> {
        let needed: HashSet<InfoHash> = self
            .store
            .read()
            .unwrap()
            .needs_static()
            .into_iter()
            .collect();
        if !all && needed.is_empty() {
            return Ok(());
        }
        let mut rows: Vec<StaticRow> = self.rows(client, "main").await?;
        if !all {
            rows.retain(|r| {
                r.hash
                    .parse::<InfoHash>()
                    .is_ok_and(|h| needed.contains(&h))
            });
        }
        let d = self.store.write().unwrap().apply_static(rows, now);
        self.absorb(d);
        Ok(())
    }

    async fn poll_swarm(&mut self, client: &Client, now: Instant) -> Result<(), RpcError> {
        let rows: Vec<SwarmRow> = self.rows(client, "main").await?;
        let d = self.store.write().unwrap().apply_swarm(rows, now);
        self.absorb(d);
        Ok(())
    }

    /// Slim fields for specific torrents, one call per field (a multicall/batch).
    async fn poll_subset(
        &mut self,
        client: &Client,
        mut hashes: Vec<InfoHash>,
        now: Instant,
    ) -> Result<(), RpcError> {
        hashes.sort();
        hashes.dedup();
        if hashes.is_empty() {
            return Ok(());
        }
        let fields = SlimRow::FIELDS;
        let calls: Vec<Call> = hashes
            .iter()
            .flat_map(|h| {
                let h = h.to_string();
                fields.iter().map(move |f| cmd::d::field_call(&h, *f))
            })
            .collect();
        let results = self.timed(client.multicall(&calls)).await?;
        let mut rows = Vec::with_capacity(hashes.len());
        for chunk in results.chunks(fields.len()) {
            let mut row = SlimRow::default();
            let mut ok = true;
            for (col, r) in chunk.iter().enumerate() {
                let cell = match r {
                    Ok(Value::Int(i)) => Cell::Int(*i),
                    Ok(Value::Bool(b)) => Cell::Int(*b as i64),
                    Ok(Value::String(s)) => Cell::Str(s),
                    // Gone since the last full poll; that poll will remove it.
                    _ => {
                        ok = false;
                        break;
                    }
                };
                if row.set(col, cell).is_err() {
                    ok = false;
                    break;
                }
            }
            if ok {
                rows.push(row);
            }
        }
        let d = self
            .store
            .write()
            .unwrap()
            .apply_slim(rows, Scope::Subset, now);
        self.absorb(d);
        Ok(())
    }

    async fn poll_global(&mut self, client: &Client) -> Result<(), RpcError> {
        use rtorrent_rpc::cmd::{system, throttle};
        let calls = [
            throttle::global_down_rate(),
            throttle::global_up_rate(),
            throttle::global_down_max_rate(),
            throttle::global_up_max_rate(),
            throttle::global_down_total(),
            throttle::global_up_total(),
            system::listen_port(),
            system::dht_statistics(),
            system::pex(),
            Call::new("directory.default", vec![]),
        ];
        let r = self.timed(client.multicall(&calls)).await?;
        let int = |i: usize| r[i].as_ref().ok().and_then(Value::as_i64).unwrap_or(0);
        let stats = GlobalStats {
            down_rate: int(0).max(0) as u64,
            up_rate: int(1).max(0) as u64,
            down_limit: int(2).max(0) as u64,
            up_limit: int(3).max(0) as u64,
            down_total: int(4).max(0) as u64,
            up_total: int(5).max(0) as u64,
            listen_port: int(6),
            dht_nodes: r[7]
                .as_ref()
                .ok()
                .and_then(|v| v.get("nodes"))
                .and_then(Value::as_i64),
            pex: r[8].as_ref().ok().and_then(Value::as_i64).map(|v| v != 0),
            default_dir: r[9]
                .as_ref()
                .ok()
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
        };
        self.emit(Event::Global(stats));
        Ok(())
    }

    async fn poll_detail(
        &mut self,
        client: &Client,
        hash: InfoHash,
        tab: DetailTab,
    ) -> Result<(), RpcError> {
        let h = hash.to_string();
        let detail = match tab {
            DetailTab::Peers => Detail::Peers(hash, self.timed(client.peers::<PeerRow>(&h)).await?),
            DetailTab::Files => Detail::Files(hash, self.timed(client.files::<FileRow>(&h)).await?),
            DetailTab::Trackers => {
                Detail::Trackers(hash, self.timed(client.trackers::<TrackerRow>(&h)).await?)
            }
            DetailTab::General => {
                use DownloadField as F;
                let fields = [
                    F::Bitfield,
                    F::ChunksSeen,
                    F::SizeChunks,
                    F::CompletedChunks,
                    F::SkipTotal,
                    F::PeersMax,
                    F::PeersConnected,
                    F::TimestampStarted,
                    F::TrackerNextAnnounce,
                ];
                let calls: Vec<Call> = fields.iter().map(|f| cmd::d::field_call(&h, *f)).collect();
                let r = self.timed(client.multicall(&calls)).await?;
                let s = |i: usize| {
                    r[i].as_ref()
                        .ok()
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned()
                };
                let n = |i: usize| r[i].as_ref().ok().and_then(Value::as_i64).unwrap_or(0);
                Detail::General(crate::detail::GeneralDetail {
                    hash,
                    bitfield: s(0),
                    chunks_seen: s(1),
                    size_chunks: n(2).max(0) as u64,
                    completed_chunks: n(3).max(0) as u64,
                    wasted: n(4).max(0) as u64,
                    peers_max: n(5).max(0) as u64,
                    peers_connected: n(6).max(0) as u64,
                    started_at: n(7),
                    next_announce: crate::detail::next_announce(&s(8)),
                })
            }
            DetailTab::Log => return Ok(()),
        };
        self.emit(Event::Detail(detail));
        Ok(())
    }

    /// Run a user command: optimistic update, chunked multicall, revert on failure (E2.4).
    async fn execute(
        &mut self,
        client: &Client,
        id: u64,
        action: Action,
        targets: Vec<InfoHash>,
    ) -> Result<(), RpcError> {
        let schedule_mode = self.transfer_mode();
        let scheduled = self.inputs.lock().unwrap().schedule.is_some();
        let queue_starts = if matches!(action, Action::Start | Action::Add(_)) {
            let enabled = self.inputs.lock().unwrap().queue.is_some();
            let now = Instant::now();
            let result = self
                .queue_lease
                .refresh(client, enabled || self.queue_was_on, now)
                .await;
            self.soft("queue lease", result)?;
            enabled || self.queue_lease.other_owns(now)
        } else {
            false
        };
        // Adds and removes leave gaps in the queue positions; renumber on the next pass.
        if matches!(action, Action::Add(_) | Action::Remove) {
            self.queue_repaired = false;
        }
        match action {
            Action::Add(req) => return self.add(client, id, req, queue_starts).await,
            Action::SetDirectory { dir, exact } => {
                return self.set_directory(client, id, targets, dir, exact).await;
            }
            Action::QueueMove(mv) => return self.queue_move(client, id, targets, mv).await,
            Action::ForceStart(on) => {
                use crate::queue::{FORCED_KEY, QUEUED_KEY};
                let calls: Vec<Call> = targets
                    .iter()
                    .flat_map(|h| {
                        let complete = {
                            let store = self.store.read().unwrap();
                            store
                                .id(h)
                                .is_some_and(|row| store.hot(row).has(flag::COMPLETE))
                        };
                        let h = h.to_string();
                        if on && schedule_mode.blocks(complete) {
                            return vec![
                                cmd::d::custom_set(&h, crate::transfer_schedule::HOLD, "1"),
                                cmd::d::stop(&h),
                                cmd::d::custom_set(&h, FORCED_KEY, ""),
                                cmd::d::custom_set(&h, QUEUED_KEY, ""),
                                cmd::d::custom_set(&h, "rstorrent.paused", ""),
                            ];
                        }
                        let mut c = vec![cmd::d::custom_set(
                            &h,
                            FORCED_KEY,
                            if on { "1" } else { "" },
                        )];
                        if on {
                            c.push(cmd::d::custom_set(&h, QUEUED_KEY, ""));
                            c.push(cmd::d::start(&h));
                        }
                        c
                    })
                    .collect();
                self.reconcile.extend(targets.iter().copied());
                return self.run_calls(client, id, Ok(calls), "Force start").await;
            }
            Action::SetGlobalLimits { down, up } => {
                use rtorrent_rpc::cmd::throttle;
                let calls = vec![
                    throttle::global_down_max_rate_set(down as i64),
                    throttle::global_up_max_rate_set(up as i64),
                ];
                let r = self
                    .run_calls(client, id, Ok(calls), "Setting limits")
                    .await;
                let g = self.poll_global(client).await;
                return r.and(self.soft("global", g));
            }
            Action::SetTorrentLimits { down_kib, up_kib } => {
                return self
                    .set_torrent_limits(client, id, targets, down_kib, up_kib)
                    .await;
            }
            Action::SetDaemon(method, mut params) => {
                params.insert(0, Value::from(""));
                let r = self
                    .run_calls(
                        client,
                        id,
                        Ok(vec![Call::new(method, params)]),
                        "Daemon setting",
                    )
                    .await;
                let g = self.poll_global(client).await;
                return r.and(self.soft("global", g));
            }
            Action::ReadDaemon => return self.read_daemon(client, id).await,
            Action::InspectSupportHooks => {
                let calls: Vec<_> = ["event.download.finished", "event.download.hash_done"]
                    .into_iter()
                    .map(|event| {
                        Call::new(
                            "method.has_key",
                            vec!["".into(), event.into(), "rstorrent_move".into()],
                        )
                    })
                    .collect();
                let replies = self.timed(client.multicall(&calls)).await;
                let count = match replies {
                    Ok(replies) if replies.len() == 2 => {
                        replies.into_iter().try_fold(0u8, |count, result| {
                            result
                                .ok()
                                .and_then(|value| value.as_i64())
                                .map(|n| count + u8::from(n != 0))
                        })
                    }
                    _ => None,
                };
                self.emit(Event::SupportHooks { id, count });
                return Ok(());
            }
            Action::SetSeedingRatio(on) => return self.set_seeding_ratio(client, id, on).await,
            Action::SetMoveTemplate(template) => {
                return self.set_move_template(client, id, &template).await;
            }
            Action::FilePriorities(_)
            | Action::BanPeers(_)
            | Action::DisconnectPeers(_)
            | Action::EnableTrackers(..)
            | Action::AddTrackers(_) => {
                let calls = detail_calls(&action, &targets);
                return self
                    .run_calls(client, id, calls, detail_verb(&action))
                    .await;
            }
            Action::Move {
                to_dir,
                data,
                recheck,
            } => {
                return self
                    .move_storage(client, id, targets, to_dir, data, recheck)
                    .await;
            }
            Action::DeleteRemote(paths) => {
                let calls: Result<Vec<Call>, String> = paths
                    .iter()
                    .map(|p| {
                        if safe_remote_path(p) {
                            Ok(Call::new(
                                "execute.throw",
                                vec![
                                    "".into(),
                                    "rm".into(),
                                    "-rf".into(),
                                    "--".into(),
                                    p.as_str().into(),
                                ],
                            ))
                        } else {
                            Err(format!("refusing to delete {p:?}"))
                        }
                    })
                    .collect();
                return self.run_calls(client, id, calls, "Delete").await;
            }
            Action::MoveRemote { from, to_dir } => {
                let calls = if safe_remote_path(&from) && safe_remote_path(&to_dir) {
                    Ok(vec![
                        Call::new(
                            "execute.throw",
                            vec![
                                "".into(),
                                "mkdir".into(),
                                "-p".into(),
                                "--".into(),
                                to_dir.as_str().into(),
                            ],
                        ),
                        Call::new(
                            "execute.throw",
                            vec![
                                "".into(),
                                "mv".into(),
                                "--".into(),
                                from.as_str().into(),
                                to_dir.as_str().into(),
                            ],
                        ),
                    ])
                } else {
                    Err(format!("refusing to move {from:?} to {to_dir:?}"))
                };
                return self.run_calls(client, id, calls, "Move").await;
            }
            _ => {}
        }
        let now = Instant::now();
        // Optimistic state, remembering what to restore.
        let mut before = Vec::new();
        let mut was_paused = Vec::with_capacity(targets.len());
        let mut wait_for_slot = HashSet::new();
        let mut wait_for_schedule = HashSet::new();
        let mut already_started = HashSet::new();
        {
            let mut store = self.store.write().unwrap();
            for hash in &targets {
                let row = store.id(hash);
                let paused = row.is_some_and(|r| {
                    store.hot(r).has(flag::STARTED) && !store.hot(r).has(flag::ACTIVE)
                });
                was_paused.push(paused);
                if matches!(action, Action::Start)
                    && schedule_mode.blocks(row.is_some_and(|id| store.hot(id).has(flag::COMPLETE)))
                {
                    wait_for_schedule.insert(*hash);
                    continue;
                }
                if queue_starts && matches!(action, Action::Start) {
                    if row.is_some_and(|r| {
                        let h = store.hot(r);
                        h.has(flag::STARTED)
                            && !h.has(flag::PAUSED_BY_US)
                            && (h.has(flag::ACTIVE)
                                || h.has(flag::HASHING)
                                || self.queue_starting.contains(hash))
                    }) {
                        already_started.insert(*hash);
                        continue;
                    }
                    if !row.is_some_and(|r| store.hot(r).has(flag::FORCED)) {
                        wait_for_slot.insert(*hash);
                        continue;
                    }
                }
                let optimistic = match action {
                    Action::Start => Some((true, true)),
                    Action::Pause => Some((true, false)),
                    Action::Stop => Some((false, false)),
                    _ => None,
                };
                if let (Some(r), Some((started, active))) = (row, optimistic)
                    && let Some((ch, prev)) = store.set_optimistic(r, started, active, now)
                {
                    before.push((r, *hash, prev));
                    self.pending.changed.push((r, ch));
                }
            }
        }
        self.flush();

        let calls_for = |hash: &InfoHash, paused: bool| -> Vec<Call> {
            let h = hash.to_string();
            let mut calls = match &action {
                Action::Start if wait_for_schedule.contains(hash) => vec![
                    cmd::d::custom_set(&h, crate::transfer_schedule::HOLD, "1"),
                    cmd::d::stop(&h),
                    cmd::d::custom_set(&h, crate::queue::QUEUED_KEY, ""),
                    cmd::d::custom_set(&h, crate::queue::FORCED_KEY, ""),
                    cmd::d::custom_set(&h, "rstorrent.paused", ""),
                ],
                Action::Start if already_started.contains(hash) => vec![],
                Action::Start if wait_for_slot.contains(hash) => vec![
                    cmd::d::stop(&h),
                    cmd::d::custom_set(&h, "rstorrent.paused", ""),
                    cmd::d::custom_set(&h, crate::queue::QUEUED_KEY, "1"),
                ],
                Action::Start if paused => vec![
                    cmd::d::resume(&h),
                    cmd::d::custom_set(&h, "rstorrent.paused", ""),
                ],
                Action::Start => vec![
                    cmd::d::start(&h),
                    cmd::d::custom_set(&h, "rstorrent.paused", ""),
                ],
                // Pausing or stopping takes a torrent out of the queue (E10.1).
                Action::Pause => vec![
                    cmd::d::pause(&h),
                    cmd::d::custom_set(&h, "rstorrent.paused", "1"),
                    cmd::d::custom_set(&h, crate::queue::QUEUED_KEY, ""),
                ],
                Action::Stop => vec![
                    cmd::d::stop(&h),
                    cmd::d::close(&h),
                    cmd::d::custom_set(&h, crate::queue::QUEUED_KEY, ""),
                ],
                Action::Recheck => vec![cmd::d::check_hash(&h)],
                Action::Reannounce => vec![cmd::d::tracker_announce(&h)],
                Action::Remove => vec![cmd::d::erase(&h)],
                Action::SetCategory(label) => vec![cmd::d::custom1_set(&h, label)],
                Action::Add(_)
                | Action::SetDirectory { .. }
                | Action::Move { .. }
                | Action::QueueMove(_)
                | Action::ForceStart(_)
                | Action::SetGlobalLimits { .. }
                | Action::SetTorrentLimits { .. }
                | Action::SetDaemon(..)
                | Action::ReadDaemon
                | Action::InspectSupportHooks
                | Action::SetSeedingRatio(_)
                | Action::SetMoveTemplate(_)
                | Action::FilePriorities(_)
                | Action::BanPeers(_)
                | Action::DisconnectPeers(_)
                | Action::EnableTrackers(..)
                | Action::AddTrackers(_)
                | Action::DeleteRemote(_)
                | Action::MoveRemote { .. } => {
                    unreachable!("handled above")
                }
            };
            if scheduled && matches!(action, Action::Pause | Action::Stop) {
                calls.push(cmd::d::custom_set(&h, crate::transfer_schedule::HOLD, ""));
            }
            calls
        };
        let mut failed: Vec<(InfoHash, String)> = Vec::new();
        let pairs: Vec<(InfoHash, bool)> = targets.iter().copied().zip(was_paused).collect();
        for chunk in pairs.chunks(self.config.batch.max(1)) {
            let mut owners = Vec::new();
            let mut calls = Vec::new();
            for (hash, paused) in chunk {
                for c in calls_for(hash, *paused) {
                    owners.push(*hash);
                    calls.push(c);
                }
            }
            let results = self.timed(client.multicall(&calls)).await;
            match results {
                Ok(results) => {
                    for (owner, r) in owners.into_iter().zip(results) {
                        if let Err(e) = r
                            && !failed.iter().any(|(h, _)| *h == owner)
                        {
                            failed.push((owner, e.to_string()));
                        }
                    }
                }
                Err(e) if is_transport(&e) => {
                    self.revert(&before, None);
                    self.emit(Event::CommandDone {
                        id,
                        error: Some(e.to_string()),
                    });
                    return Err(e);
                }
                Err(e) => failed.extend(chunk.iter().map(|(h, _)| (*h, e.to_string()))),
            }
        }
        let failed_set: HashSet<InfoHash> = failed.iter().map(|(h, _)| *h).collect();
        self.revert(&before, Some(&failed_set));
        for (hash, err) in &failed {
            self.note(
                Some(*hash),
                Level::Error,
                format!("{action:?} failed: {err}"),
            );
        }
        let error = (!failed.is_empty()).then(|| {
            format!(
                "{} of {} failed: {}",
                failed.len(),
                targets.len(),
                failed[0].1
            )
        });
        self.emit(Event::CommandDone { id, error });
        // Confirm next turn: a subset poll of these torrents, or a full poll for removals
        // (only a full poll drops rows).
        if action == Action::Remove {
            self.full_soon = true;
        } else {
            self.reconcile
                .extend(targets.iter().filter(|h| !failed_set.contains(h)));
        }
        Ok(())
    }

    /// Run `calls` in order (stopping at the first failure); report through `CommandDone`.
    async fn run_calls(
        &mut self,
        client: &Client,
        id: u64,
        calls: Result<Vec<Call>, String>,
        what: &str,
    ) -> Result<(), RpcError> {
        let calls = match calls {
            Ok(c) => c,
            Err(e) => {
                self.note(None, Level::Error, format!("{what}: {e}"));
                self.emit(Event::CommandDone { id, error: Some(e) });
                return Ok(());
            }
        };
        let mut error = None;
        for c in &calls {
            if let Err(e) = self.timed(client.run(c)).await {
                if is_transport(&e) {
                    self.emit(Event::CommandDone {
                        id,
                        error: Some(e.to_string()),
                    });
                    return Err(e);
                }
                error = Some(format!("{what} failed: {e}"));
                break;
            }
        }
        if let Some(e) = &error {
            self.note(None, Level::Error, e.clone());
        }
        self.emit(Event::CommandDone { id, error });
        Ok(())
    }

    /// Add a torrent: refuse duplicates, load, then apply file priorities (E6.1).
    async fn add(
        &mut self,
        client: &Client,
        id: u64,
        mut req: AddRequest,
        queue_starts: bool,
    ) -> Result<(), RpcError> {
        let hash = match &req.source {
            AddSource::Torrent { hash, .. } => Some(*hash),
            AddSource::Uri { hash, .. } => *hash,
        };
        if let Some(h) = hash
            && self.store.read().unwrap().id(&h).is_some()
        {
            self.emit(Event::CommandDone {
                id,
                error: Some("Already added".into()),
            });
            return Ok(());
        }
        if req.options.iter().any(|option| {
            matches!(option, cmd::LoadOption::Custom(key, value)
            if key == "rstorrent.move_to" && !value.is_empty())
        }) && let Err(e) = self.install_move_hook(client).await
        {
            self.emit(Event::CommandDone {
                id,
                error: Some(format!("Could not set up move on completion: {e}")),
            });
            return if is_transport(&e) { Err(e) } else { Ok(()) };
        }
        if req.start && self.transfer_mode().blocks(false) {
            req.start = false;
            req.options.push(cmd::LoadOption::Custom(
                crate::transfer_schedule::HOLD.into(),
                "1".into(),
            ));
        } else if queue_starts && req.start {
            req.start = false;
            req.options.push(cmd::LoadOption::Custom(
                crate::queue::QUEUED_KEY.into(),
                "1".into(),
            ));
        }
        let call = match &req.source {
            AddSource::Torrent { bytes, .. } => {
                cmd::load::raw(bytes.clone(), req.start, &req.options)
            }
            AddSource::Uri { uri, .. } => cmd::load::uri(uri, req.start, &req.options),
        };
        if let Err(e) = self.timed(client.run(&call)).await {
            if is_transport(&e) {
                self.emit(Event::CommandDone {
                    id,
                    error: Some(e.to_string()),
                });
                return Err(e);
            }
            self.emit(Event::CommandDone {
                id,
                error: Some(format!("rtorrent refused the torrent: {e}")),
            });
            return Ok(());
        }
        let mut error = None;
        if let Some(h) = hash
            && req
                .priorities
                .iter()
                .any(|p| *p != cmd::FilePriority::Normal)
        {
            let hs = h.to_string();
            let mut calls: Vec<Call> = req
                .priorities
                .iter()
                .enumerate()
                .map(|(i, p)| cmd::f::priority_set(&hs, i, *p))
                .collect();
            calls.push(cmd::d::update_priorities(&hs));
            if let Ok(results) = self.timed(client.multicall(&calls)).await
                && let Some(Err(e)) = results.into_iter().find(|r| r.is_err())
            {
                error = Some(format!("Added, but file priorities weren't applied: {e}"));
            }
        }
        if let Some(h) = hash {
            self.note(Some(h), Level::Info, "Added".into());
        }
        self.full_soon = true;
        self.emit(Event::CommandDone { id, error });
        Ok(())
    }

    /// Stop, repoint, and restart what was running (E6.6, the daemon side).
    async fn set_directory(
        &mut self,
        client: &Client,
        id: u64,
        targets: Vec<InfoHash>,
        dir: String,
        exact: bool,
    ) -> Result<(), RpcError> {
        let running: Vec<bool> = {
            let store = self.store.read().unwrap();
            targets
                .iter()
                .map(|h| store.id(h).is_some_and(|r| store.hot(r).has(flag::STARTED)))
                .collect()
        };
        let mut calls = Vec::new();
        for (h, was_running) in targets.iter().zip(&running) {
            let hs = h.to_string();
            if *was_running {
                calls.push(cmd::d::stop(&hs));
            }
            calls.push(cmd::d::close(&hs));
            calls.push(if exact {
                cmd::d::directory_base_set(&hs, &dir)
            } else {
                cmd::d::directory_set(&hs, &dir)
            });
            if *was_running {
                calls.push(cmd::d::start(&hs));
            }
        }
        let results = self.timed(client.multicall(&calls)).await;
        let error = match results {
            Ok(r) => r
                .into_iter()
                .find_map(|r| r.err())
                .map(|e| format!("Move failed: {e}")),
            Err(e) if is_transport(&e) => {
                self.emit(Event::CommandDone {
                    id,
                    error: Some(e.to_string()),
                });
                return Err(e);
            }
            Err(e) => Some(e.to_string()),
        };
        let note = error
            .clone()
            .unwrap_or_else(|| format!("Save path set to {dir}"));
        let level = if error.is_some() {
            Level::Error
        } else {
            Level::Info
        };
        for h in &targets {
            self.note(Some(*h), level, note.clone());
        }
        self.reconcile.extend(targets);
        self.emit(Event::CommandDone { id, error });
        Ok(())
    }

    /// Per-torrent limits (E8.3): define the group, then assign it. rtorrent refuses to
    /// change an active download's throttle, so active ones are paused around it.
    async fn set_torrent_limits(
        &mut self,
        client: &Client,
        id: u64,
        targets: Vec<InfoHash>,
        down_kib: u64,
        up_kib: u64,
    ) -> Result<(), RpcError> {
        use rtorrent_rpc::cmd::throttle;
        let name = throttle_group(down_kib, up_kib);
        let mut calls = Vec::new();
        if !name.is_empty() {
            calls.push(throttle::down_group(&name, down_kib));
            calls.push(throttle::up_group(&name, up_kib));
        }
        {
            let store = self.store.read().unwrap();
            for h in &targets {
                let Some(r) = store.id(h) else { continue };
                let hs = h.to_string();
                let active = store.hot(r).has(flag::ACTIVE);
                if active {
                    calls.push(cmd::d::pause(&hs));
                }
                calls.push(cmd::d::throttle_name_set(&hs, &name));
                if active {
                    calls.push(cmd::d::resume(&hs));
                }
            }
        }
        let results = self.timed(client.multicall(&calls)).await;
        let error = match results {
            Ok(r) => r
                .into_iter()
                .find_map(|r| r.err())
                .map(|e| format!("Setting limits failed: {e}")),
            Err(e) if is_transport(&e) => {
                self.emit(Event::CommandDone {
                    id,
                    error: Some(e.to_string()),
                });
                return Err(e);
            }
            Err(e) => Some(e.to_string()),
        };
        self.reconcile.extend(targets.iter().copied());
        // The throttle name is a static (T3) field: read back just these torrents' now.
        let reads: Vec<Call> = targets
            .iter()
            .map(|h| cmd::d::field_call(&h.to_string(), DownloadField::ThrottleName))
            .collect();
        let back = self.timed(client.multicall(&reads)).await;
        if let Ok(names) = &back {
            let now = Instant::now();
            for (h, r) in targets.iter().zip(names) {
                if let Ok(Value::String(name)) = r {
                    let d = self.store.write().unwrap().set_throttle(h, name, now);
                    self.absorb(d);
                }
            }
        }
        self.emit(Event::CommandDone { id, error });
        self.soft("throttle names", back.map(|_| ()))
    }

    async fn install_move_hook(&mut self, client: &Client) -> Result<(), RpcError> {
        let install = rtorrent_rpc::move_rule::install();
        let results = self.timed(client.multicall(&install)).await?;
        for (call, result) in install.iter().zip(results) {
            // method.insert faults for names that exist already; that's expected.
            if call.method != "method.insert" {
                result?;
            }
        }
        Ok(())
    }

    async fn set_move_template(
        &mut self,
        client: &Client,
        id: u64,
        template: &str,
    ) -> Result<(), RpcError> {
        use rtorrent_rpc::move_rule;
        let set = match move_rule::template_set(template) {
            Ok(calls) => calls,
            Err(e) => {
                self.emit(Event::CommandDone { id, error: Some(e) });
                return Ok(());
            }
        };
        let mut error = match self.install_move_hook(client).await {
            Ok(()) => None,
            Err(e) if is_transport(&e) => {
                self.emit(Event::CommandDone {
                    id,
                    error: Some(e.to_string()),
                });
                return Err(e);
            }
            Err(e) => Some(format!("Move completed to: {e}")),
        };
        if error.is_none() {
            error = match self.timed(client.multicall(&set)).await {
                Ok(results) => results
                    .iter()
                    .find_map(|r| r.as_ref().err())
                    .map(|e| format!("Move completed to: {e}")),
                Err(e) => Some(format!("Move completed to: {e}")),
            };
        }
        if let Some(e) = &error {
            self.note(None, Level::Error, e.clone());
        }
        self.emit(Event::CommandDone { id, error });
        Ok(())
    }

    async fn set_seeding_ratio(
        &mut self,
        client: &Client,
        id: u64,
        on: bool,
    ) -> Result<(), RpcError> {
        let calls = rtorrent_rpc::cmd::system::seeding_ratio_switch(on);
        let error = match self.timed(client.multicall(&calls)).await {
            Ok(r) => r
                .iter()
                .skip(1)
                .find_map(|r| r.as_ref().err())
                .map(|e| format!("Stop seeding at ratio failed: {e}")),
            Err(e) if is_transport(&e) => {
                self.emit(Event::CommandDone {
                    id,
                    error: Some(e.to_string()),
                });
                return Err(e);
            }
            Err(e) => Some(format!("Stop seeding at ratio failed: {e}")),
        };
        if let Some(e) = &error {
            self.note(None, Level::Error, e.clone());
        }
        self.emit(Event::CommandDone { id, error });
        Ok(())
    }

    async fn read_daemon(&mut self, client: &Client, id: u64) -> Result<(), RpcError> {
        use rtorrent_rpc::cmd::system;
        let names = [
            "network.port_range",
            "network.port_random",
            "throttle.max_peers.normal",
            "throttle.max_peers.seed",
            "throttle.max_uploads",
            "throttle.max_uploads.global",
            "throttle.max_downloads.global",
            "directory.default",
        ];
        let mut calls: Vec<Call> = names.iter().map(|n| Call::new(*n, vec![])).collect();
        calls.push(system::dht_statistics());
        calls.push(system::pex());
        for name in [
            system::RATIO_ENABLED,
            system::RATIO_MIN,
            system::RATIO_MAX,
            system::RATIO_UPLOAD,
        ] {
            calls.push(Call::new(name, vec![Value::from("")]));
        }
        calls.extend(rtorrent_rpc::move_rule::template_read());
        let r = match self.timed(client.multicall(&calls)).await {
            Ok(r) => r,
            Err(e) if is_transport(&e) => {
                self.emit(Event::CommandDone {
                    id,
                    error: Some(e.to_string()),
                });
                return Err(e);
            }
            Err(e) => {
                self.emit(Event::CommandDone {
                    id,
                    error: Some(e.to_string()),
                });
                return Ok(());
            }
        };
        let s = |i: usize| {
            r[i].as_ref()
                .ok()
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        let n = |i: usize| r[i].as_ref().ok().and_then(Value::as_i64).unwrap_or(0);
        let settings = DaemonSettings {
            port_range: s(0),
            port_random: n(1) != 0,
            max_peers: n(2),
            max_peers_seed: n(3),
            max_uploads: n(4),
            max_uploads_global: n(5),
            max_downloads_global: n(6),
            default_dir: s(7),
            dht: r[8]
                .as_ref()
                .ok()
                .and_then(|v| v.get("dht"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            pex: n(9) != 0,
            // A missing variable (fault) reads as off.
            ratio_enabled: n(10) != 0,
            ratio_min: n(11),
            ratio_max: n(12),
            ratio_upload: n(13),
            // Faults mean the rule isn't installed: nothing moves.
            move_completed: rtorrent_rpc::move_rule::template_of(&s(14), &s(15), n(16) != 0),
        };
        self.emit(Event::Daemon(settings));
        self.emit(Event::CommandDone { id, error: None });
        Ok(())
    }

    /// Queue order: by position, unpositioned ones last by add time.
    fn queue_order(&self) -> Vec<InfoHash> {
        let store = self.store.read().unwrap();
        let mut rows: Vec<(u32, i64, InfoHash)> = store
            .ids()
            .map(|id| {
                let c = store.cold(id);
                (c.queue_position.unwrap_or(u32::MAX), c.added, c.hash)
            })
            .collect();
        rows.sort_unstable();
        rows.into_iter().map(|(_, _, h)| h).collect()
    }

    /// Write queue positions (chunked, E10.2) and record them in the store.
    async fn write_positions(&mut self, changes: Vec<(InfoHash, u32)>) -> Vec<Call> {
        let now = Instant::now();
        let mut calls = Vec::with_capacity(changes.len());
        for (h, pos) in changes {
            calls.push(cmd::d::custom_set(
                &h.to_string(),
                crate::queue::POSITION_KEY,
                &pos.to_string(),
            ));
            let d = self.store.write().unwrap().set_queue_position(&h, pos, now);
            self.absorb(d);
        }
        calls
    }

    async fn run_chunked(
        &mut self,
        client: &Client,
        calls: Vec<Call>,
    ) -> Result<Option<String>, RpcError> {
        let mut first_error = None;
        for chunk in calls.chunks(self.config.batch.max(1)) {
            match self.timed(client.multicall(chunk)).await {
                Ok(results) => {
                    if first_error.is_none() {
                        first_error = results
                            .into_iter()
                            .find_map(|r| r.err())
                            .map(|e| e.to_string());
                    }
                }
                Err(e) if is_transport(&e) => return Err(e),
                Err(e) => first_error = first_error.or(Some(e.to_string())),
            }
        }
        Ok(first_error)
    }

    async fn queue_move(
        &mut self,
        client: &Client,
        id: u64,
        targets: Vec<InfoHash>,
        mv: crate::queue::QueueMove,
    ) -> Result<(), RpcError> {
        let order = self.queue_order();
        let selected: HashSet<InfoHash> = targets.into_iter().collect();
        let new = crate::queue::reorder(&order, &selected, mv);
        let changes = {
            let store = self.store.read().unwrap();
            crate::queue::position_changes(&new, |h| {
                store.id(h).and_then(|r| store.cold(r).queue_position)
            })
        };
        let calls = self.write_positions(changes).await;
        let error = match self.run_chunked(client, calls).await {
            Ok(e) => e.map(|e| format!("Reordering failed: {e}")),
            Err(e) => {
                self.emit(Event::CommandDone {
                    id,
                    error: Some(e.to_string()),
                });
                return Err(e);
            }
        };
        self.queue_repaired = true;
        self.emit(Event::CommandDone { id, error });
        Ok(())
    }

    /// One queue pass (E10.1): repair positions if needed, then start or hold torrents so
    /// the limits hold. Runs every second while the queue is on.
    async fn run_queue(
        &mut self,
        client: &Client,
        queue: Option<crate::queue::QueueConfig>,
        now: Instant,
    ) -> Result<(), RpcError> {
        use crate::queue::{Candidate, QUEUED_KEY, decide, repair};
        self.queue_lease
            .refresh(client, queue.is_some() || self.queue_was_on, now)
            .await?;
        let now_lease = Instant::now();
        self.inputs.lock().unwrap().queue_ownership = if self.queue_lease.owns(now_lease) {
            QueueOwnership::This
        } else if self.queue_lease.other_owns(now_lease) {
            QueueOwnership::Other
        } else {
            QueueOwnership::None
        };
        if !self.queue_lease.owns(Instant::now()) {
            self.queue_repaired = false;
            self.queue_was_on = false;
            self.slow_since.clear();
            self.queue_starting.clear();
            return Ok(());
        }
        let mode = self.transfer_mode();
        let Some(cfg) = queue else {
            // Turned off: release whatever was waiting.
            if self.queue_was_on {
                let (waiting, blocked): (Vec<InfoHash>, bool) = {
                    let store = self.store.read().unwrap();
                    let mut blocked = false;
                    let waiting = store
                        .ids()
                        .filter(|id| {
                            let hot = store.hot(*id);
                            let waiting = hot.has(flag::QUEUED);
                            let held = mode.blocks(hot.has(flag::COMPLETE));
                            blocked |= held && waiting;
                            waiting && !held
                        })
                        .map(|id| store.cold(id).hash)
                        .collect();
                    (waiting, blocked)
                };
                if waiting.is_empty() && !blocked {
                    self.queue_was_on = false;
                    self.queue_lease.release(client).await?;
                } else {
                    self.start_waiters(client, &waiting).await?;
                }
            }
            return Ok(());
        };
        self.queue_was_on = true;
        // Positions come with the static fields; wait until every torrent has them.
        if !self.store.read().unwrap().needs_static().is_empty() {
            return Ok(());
        }
        if !self.queue_repaired || self.queue_needs_fresh {
            self.poll_full(client, now).await?;
            self.queue_needs_fresh = false;
            if !self.store.read().unwrap().needs_static().is_empty() {
                self.full_soon = true;
                return Ok(());
            }
        }
        if !self.queue_repaired {
            let rows: Vec<(InfoHash, Option<u32>, i64)> = {
                let store = self.store.read().unwrap();
                store
                    .ids()
                    .map(|id| {
                        let c = store.cold(id);
                        (c.hash, c.queue_position, c.added)
                    })
                    .collect()
            };
            let changes = repair(&rows);
            if !changes.is_empty() {
                self.note(
                    None,
                    Level::Info,
                    format!("Queue: renumbered {} position(s)", changes.len()),
                );
            }
            let calls = self.write_positions(changes).await;
            self.run_chunked(client, calls).await?;
            self.queue_repaired = true;
        }
        let slow_bps = cfg.slow_kib as u64 * 1024;
        let slow_after = Duration::from_secs(cfg.slow_minutes as u64 * 60);
        let candidates: Vec<Candidate> = {
            let store = self.store.read().unwrap();
            store
                .ids()
                .filter_map(|id| {
                    let (h, c) = (store.hot(id), store.cold(id));
                    let running = h.has(flag::STARTED)
                        && !h.has(flag::PAUSED_BY_US)
                        && (h.has(flag::ACTIVE)
                            || h.has(flag::HASHING)
                            || self.queue_starting.contains(&c.hash));
                    if !running || h.has(flag::ACTIVE) {
                        self.queue_starting.remove(&c.hash);
                    }
                    let complete = h.has(flag::COMPLETE);
                    let rate = if complete { h.up_rate } else { h.down_rate };
                    let below = running && slow_bps > 0 && rate < slow_bps;
                    let since = if below {
                        Some(*self.slow_since.entry(c.hash).or_insert(now))
                    } else {
                        self.slow_since.remove(&c.hash);
                        None
                    };
                    if mode.blocks(complete) {
                        return None;
                    }
                    Some(Candidate {
                        hash: c.hash,
                        position: c.queue_position.unwrap_or(u32::MAX),
                        complete,
                        running,
                        queued: h.has(flag::QUEUED),
                        forced: h.has(flag::FORCED),
                        slow: since.is_some_and(|t| now.duration_since(t) >= slow_after),
                    })
                })
                .collect()
        };
        let d = decide(&candidates, &cfg);
        if d.start.is_empty() && d.hold.is_empty() {
            return Ok(());
        }
        let mut calls = Vec::new();
        for h in d.hold.iter().take(100) {
            let h = h.to_string();
            calls.push(cmd::d::custom_set(&h, QUEUED_KEY, "1"));
            calls.push(cmd::d::stop(&h));
        }
        if !calls.is_empty() {
            // Verify the releases before using their slots.
            self.reconcile.extend(d.hold.iter().take(100).copied());
            self.queue_needs_fresh = true;
            if self.queue_lease.owns(Instant::now())
                && let Some(e) = self.run_chunked(client, calls).await?
            {
                self.note(None, Level::Warn, format!("Queue: {e}"));
            }
            return Ok(());
        }
        self.start_waiters(client, &d.start).await
    }

    async fn start_waiters(
        &mut self,
        client: &Client,
        waiting: &[InfoHash],
    ) -> Result<(), RpcError> {
        if waiting.is_empty() || !self.queue_lease.owns(Instant::now()) {
            return Ok(());
        }
        let starting = &waiting[..waiting.len().min(100)];
        self.queue_starting.extend(starting.iter().copied());
        self.reconcile.extend(starting.iter().copied());
        self.queue_needs_fresh = true;
        let calls: Vec<_> = starting
            .iter()
            .map(|h| cmd::d::start(&h.to_string()))
            .collect();
        let results = self.timed(client.multicall(&calls)).await?;
        let mut confirmed = Vec::new();
        for (&h, result) in starting.iter().zip(results) {
            match result {
                Ok(_) => confirmed.push(cmd::d::custom_set(
                    &h.to_string(),
                    crate::queue::QUEUED_KEY,
                    "",
                )),
                Err(e) => {
                    self.queue_starting.remove(&h);
                    self.note(Some(h), Level::Warn, format!("Queue start: {e}"));
                }
            }
        }
        if self.queue_lease.owns(Instant::now())
            && let Some(e) = self.run_chunked(client, confirmed).await?
        {
            self.note(None, Level::Warn, format!("Queue: {e}"));
        }
        Ok(())
    }

    async fn move_storage(
        &mut self,
        client: &Client,
        id: u64,
        targets: Vec<InfoHash>,
        to_dir: String,
        data: MoveData,
        recheck: bool,
    ) -> Result<(), RpcError> {
        let to_dir = to_dir.trim_end_matches('/').to_owned();
        let jobs: Vec<MoveJob> = {
            let store = self.store.read().unwrap();
            targets
                .iter()
                .filter_map(|h| {
                    let r = store.id(h)?;
                    let (hot, cold) = (store.hot(r), store.cold(r));
                    Some(MoveJob {
                        hash: *h,
                        old_dir: cold.directory.to_string(),
                        path: crate::paths::data_path(
                            &cold.directory,
                            &cold.name,
                            hot.has(flag::MULTI_FILE),
                        ),
                        started: hot.has(flag::STARTED),
                    })
                })
                .collect()
        };
        let mut failures = 0;
        let mut last = None;
        for job in &jobs {
            match self.move_one(client, job, &to_dir, data, recheck).await {
                Ok(Ok(())) => self.note(Some(job.hash), Level::Info, format!("Moved to {to_dir}")),
                Ok(Err(e)) => {
                    failures += 1;
                    self.note(Some(job.hash), Level::Error, format!("Move failed: {e}"));
                    last = Some(e);
                }
                Err(e) if is_transport(&e) => {
                    self.reconcile.extend(targets);
                    self.emit(Event::CommandDone {
                        id,
                        error: Some(e.to_string()),
                    });
                    return Err(e);
                }
                Err(e) => {
                    failures += 1;
                    self.note(Some(job.hash), Level::Error, format!("Move failed: {e}"));
                    last = Some(e.to_string());
                }
            }
        }
        self.reconcile.extend(targets);
        let error = match (failures, last) {
            (0, _) => None,
            (1, Some(e)) if jobs.len() == 1 => Some(format!("Move failed: {e}")),
            (n, _) => Some(format!("{n} of {} moves failed; see the log", jobs.len())),
        };
        self.emit(Event::CommandDone { id, error });
        Ok(())
    }

    /// One torrent's move. The outer error ends the session; the inner one is a failure
    /// that was rolled back.
    async fn move_one(
        &mut self,
        client: &Client,
        job: &MoveJob,
        to_dir: &str,
        data: MoveData,
        recheck: bool,
    ) -> Result<Result<(), String>, RpcError> {
        let hs = job.hash.to_string();
        let restart = |calls: &mut Vec<Call>| {
            if job.started {
                calls.push(cmd::d::start(&hs));
            }
        };
        let mut calls = Vec::new();
        if job.started {
            calls.push(cmd::d::stop(&hs));
        }
        calls.push(cmd::d::close(&hs));
        if let Some(e) = self
            .timed(client.multicall(&calls))
            .await?
            .into_iter()
            .find_map(|r| r.err())
        {
            return Ok(Err(e.to_string()));
        }
        // Move the data unless it's already there.
        let moved: Option<(String, String)> = match (&job.path, data) {
            (Some(path), MoveData::Local | MoveData::Remote)
                if std::path::Path::new(path).parent() != Some(std::path::Path::new(to_dir)) =>
            {
                let parent = std::path::Path::new(path)
                    .parent()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default();
                self.note(
                    Some(job.hash),
                    Level::Info,
                    format!("Moving {path} to {to_dir}"),
                );
                if let Err(e) = self.move_data(client, path, to_dir, data).await? {
                    let mut calls = Vec::new();
                    restart(&mut calls);
                    if !calls.is_empty() {
                        let _ = self.timed(client.multicall(&calls)).await?;
                    }
                    return Ok(Err(e));
                }
                let name = std::path::Path::new(path)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                Some((format!("{to_dir}/{name}"), parent))
            }
            _ => None,
        };
        let mut calls = vec![cmd::d::directory_set(&hs, to_dir)];
        if recheck {
            calls.push(cmd::d::check_hash(&hs));
        }
        let results = self.timed(client.multicall(&calls)).await?;
        if let Some(Err(e)) = results.into_iter().next() {
            // Put everything back.
            if let Some((new_path, old_parent)) = &moved
                && let Err(back) = self.move_data(client, new_path, old_parent, data).await?
            {
                self.note(
                    Some(job.hash),
                    Level::Error,
                    format!("Couldn't move the data back: {back}"),
                );
            }
            let mut calls = vec![cmd::d::directory_base_set(&hs, &job.old_dir)];
            restart(&mut calls);
            let _ = self.timed(client.multicall(&calls)).await?;
            return Ok(Err(e.to_string()));
        }
        let mut calls = Vec::new();
        restart(&mut calls);
        if !calls.is_empty()
            && let Some(e) = self
                .timed(client.multicall(&calls))
                .await?
                .into_iter()
                .find_map(|r| r.err())
        {
            return Ok(Err(format!("moved, but couldn't restart: {e}")));
        }
        Ok(Ok(()))
    }

    async fn move_data(
        &mut self,
        client: &Client,
        from: &str,
        to_dir: &str,
        data: MoveData,
    ) -> Result<Result<(), String>, RpcError> {
        match data {
            MoveData::Keep => Ok(Ok(())),
            MoveData::Local => {
                let (from, to) = (
                    std::path::PathBuf::from(from),
                    std::path::PathBuf::from(to_dir),
                );
                Ok(
                    blocking::unblock(move || crate::paths::move_local(&from, &to))
                        .await
                        .map(|_| ())
                        .map_err(|e| e.to_string()),
                )
            }
            MoveData::Remote => {
                if !safe_remote_path(from) || !safe_remote_path(to_dir) {
                    return Ok(Err(format!("refusing to move {from:?} to {to_dir:?}")));
                }
                for args in [["mkdir", "-p", "--", to_dir], ["mv", "--", from, to_dir]] {
                    let mut params: Vec<rtorrent_rpc::Value> = vec!["".into()];
                    params.extend(args.iter().map(|a| (*a).into()));
                    match self
                        .timed(client.run(&Call::new("execute.throw", params)))
                        .await
                    {
                        Ok(_) => {}
                        Err(e) if is_transport(&e) => return Err(e),
                        Err(e) => return Ok(Err(e.to_string())),
                    }
                }
                Ok(Ok(()))
            }
        }
    }

    /// Undo optimistic state for `only` (all when `None`).
    fn revert(
        &mut self,
        before: &[(RowId, InfoHash, crate::store::Hot)],
        only: Option<&HashSet<InfoHash>>,
    ) {
        let now = Instant::now();
        let mut store = self.store.write().unwrap();
        for (row, hash, prev) in before {
            if only.is_none_or(|s| s.contains(hash)) {
                let ch = store.revert_optimistic(*row, *prev, now);
                self.pending.changed.push((*row, ch));
            }
        }
    }
}
