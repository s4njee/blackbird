//! The main window (plan E3.1): toolbar, filter sidebar, torrent table, detail pane and
//! status bar, wired to the polling engine.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use blackbird_core::engine::{ConnectionState, GlobalStats, MoveData, PollStats};
use blackbird_core::format;
use blackbird_core::managed;
use blackbird_core::profile::KeyringStore;
use blackbird_core::store::flag;
use blackbird_core::{Action, Config, EngineHandle, Event, InfoHash, Profile, SecretStore, Store};
use gpui::{
    AnyElement, App, ClipboardItem, Context, Entity, FocusHandle, Focusable, FontWeight, Hsla,
    IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, ParentElement, Pixels, Render,
    SharedString, Styled, Subscription, Task, Window, div, prelude::*, px,
};
use mkit::context_menu::{ContextMenu, ItemSelected, MenuItem};
use mkit::text_field::{InputChanged, TextField};

use crate::actions::*;
use crate::add_dialog::{AddContext, AddDialog, AddEvent, AddItem, Mode, load_files};
use crate::assets::SANS;
use crate::connect_dialog::{ConnectDialog, DialogEvent, Transport as ConnectTransport};
use crate::detail::{DetailEvent, DetailPane};
use crate::limits_dialog::{LimitsDialog, LimitsEvent};
use crate::prompt::{Prompt, PromptEvent};
use crate::remove_dialog::{RemoveDialog, RemoveEvent, RemoveSummary};
use crate::settings::{SettingsEvent, SettingsWindow};
use crate::state::{self, Tab, UiState};
use crate::table::columns::ColumnId;
use crate::table::filter::{Filter, StatusFilter, TrackerFilter};
use crate::table::view::{
    COMPACT_ROW_HEIGHT, Phase, ROW_HEIGHT, TableEvent, TorrentDrag, TorrentTable,
};
use crate::theme::{self, Palette, ThemeChoice, palette};
use crate::ui::{dot, icon, icon_button, numerals, tab_stop};
use blackbird_core::queue::QueueMove;

#[path = "activity_view.rs"]
pub(crate) mod activity_view;
#[path = "autotools.rs"]
pub(crate) mod autotools;
#[path = "disk_space.rs"]
pub mod disk_space;
#[path = "extract.rs"]
pub(crate) mod extract;
#[path = "rss_runtime.rs"]
pub(crate) mod rss_runtime;
#[path = "servers.rs"]
mod servers;
#[path = "source_list.rs"]
mod source_list;
#[path = "support_view.rs"]
pub(crate) mod support_view;
#[path = "weekly_rates.rs"]
mod weekly_rates;

/// A boxed click handler, for buttons built in a loop or closure.
type WeeklyRate = (blackbird_core::transfer_schedule::Mode, (u64, u64));

type ClickHandler = Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut App)>;

enum Splitter {
    Sidebar { start_x: Pixels, start_width: f32 },
    Inspector { start_x: Pixels, start_width: f32 },
}

/// Frame intervals for the optional overlay (`BLACKBIRD_FRAME_STATS=1`, plan E4.1).
#[derive(Default)]
struct FrameStats {
    last: Option<Instant>,
    intervals: VecDeque<Duration>,
}

impl FrameStats {
    fn tick(&mut self) {
        let now = Instant::now();
        if let Some(l) = self.last.replace(now) {
            self.intervals.push_back(now - l);
            if self.intervals.len() > 240 {
                self.intervals.pop_front();
            }
        }
    }

    fn percentile(&self, q: f64) -> Option<Duration> {
        let mut v: Vec<_> = self.intervals.iter().copied().collect();
        if v.len() < 20 {
            return None;
        }
        v.sort();
        Some(v[((v.len() - 1) as f64 * q) as usize])
    }

    fn p95(&self) -> Option<Duration> {
        let mut v: Vec<_> = self.intervals.iter().copied().collect();
        if v.len() < 20 {
            return None;
        }
        v.sort();
        Some(v[v.len() * 95 / 100])
    }
}

/// A scripted UI perf run (`BLACKBIRD_PERF_RUN=seconds`, plan E11.1): scroll, re-sort every
/// 5 s, then report frame-interval percentiles against NFR-2 and exit.
struct PerfRun {
    /// Measuring starts after a warm-up (the first sync of 10k torrents is not NFR-2).
    from: Instant,
    until: Instant,
    next_sort: Instant,
    sorts: usize,
    last: Option<Instant>,
    all: Vec<Duration>,
}

impl PerfRun {
    fn from_env() -> Option<Self> {
        let secs: u64 = std::env::var("BLACKBIRD_PERF_RUN").ok()?.parse().ok()?;
        let now = Instant::now();
        // Give the first sync time to land before measuring.
        let from = now + Duration::from_secs(10);
        Some(PerfRun {
            from,
            until: from + Duration::from_secs(secs),
            next_sort: from,
            sorts: 0,
            last: None,
            all: Vec::new(),
        })
    }
}

pub struct Shell {
    config_path: PathBuf,
    state_path: PathBuf,
    pub state: UiState,
    profile: Option<Profile>,
    engine: Option<EngineHandle>,
    extraction: extract::ExtractRuntime,
    /// Each engine's event forwarding, by profile name (E25.1).
    tasks: std::collections::HashMap<String, Task<()>>,
    /// Servers connected in the background (E25.1).
    others: Vec<servers::Server>,
    /// Servers in the order they were first connected (the Servers section's order).
    server_order: Vec<String>,
    connection: Option<ConnectionState>,
    global: GlobalStats,
    stats: Option<PollStats>,
    store: Arc<RwLock<Store>>,
    pub table: Entity<TorrentTable>,
    pub detail: Entity<DetailPane>,
    /// Tab stops for the toolbar, search and sidebar, by element id (E11.3).
    stops: std::collections::HashMap<SharedString, FocusHandle>,
    detail_painted: Option<Instant>,
    search: Entity<TextField>,
    dialog: Option<(Entity<ConnectDialog>, Subscription)>,
    menu: Option<(Entity<ContextMenu>, Subscription)>,
    prompt: Option<(Entity<Prompt>, Subscription)>,
    add: Option<(Entity<AddDialog>, Subscription)>,
    remove: Option<(Entity<RemoveDialog>, Subscription, Vec<InfoHash>)>,
    pub settings: Option<(Entity<SettingsWindow>, Subscription)>,
    limits: Option<(Entity<LimitsDialog>, Subscription)>,
    crash: Option<(Entity<crate::crash::CrashNotice>, Subscription)>,
    tray: Option<crate::tray::Tray>,
    /// The tray popover's window, while it is open (E25.5).
    popover: Option<(
        gpui::WindowHandle<crate::tray_popover::TrayPopover>,
        Entity<crate::tray_popover::TrayPopover>,
        Subscription,
    )>,
    /// The country database currently open.
    geoip_loaded: Option<String>,
    tray_tx: async_channel::Sender<crate::tray::TrayCommand>,
    /// Alt limits must be checked against the daemon after (re)connecting (E8.2).
    alt_reconcile: bool,
    /// The schedule's last verdict; it only acts when that changes (E8.2).
    schedule_last: Option<bool>,
    schedule_checked: Option<Instant>,
    autotools: autotools::WatchRuntime,
    support_journal: support_view::Journal,
    support_probe: Option<(String, u64)>,
    activity: activity_view::ActivityRuntime,
    rss: rss_runtime::RssRuntime,
    disk_space: disk_space::Runtime,
    weekly_applied: std::collections::HashMap<String, WeeklyRate>,
    weekly_pending: std::collections::HashMap<(String, u64), WeeklyRate>,
    /// When a peer last connected to us (seen in the Peers tab), for "port open" (E9.2).
    incoming_seen: Option<Instant>,
    /// What the front server's notifications have said (E25.6).
    watch: crate::notify::Watch,
    /// The front server's move-on-complete folder, for "finished" notifications.
    move_template: String,
    /// Notification buttons (Show in folder, Copy path) arrive here.
    notify_tx: async_channel::Sender<crate::notify::Command>,
    /// Remove commands whose data is deleted once rtorrent confirms the removal.
    pending_deletes: std::collections::HashMap<u64, Vec<String>>,
    /// Open the Add dialog for `pending_add` on the next render (needs a window).
    wants_add: bool,
    /// Empty-state buttons, handled on the next render (they need the window).
    wants_pick: bool,
    /// Context-menu commands that need the window, handled on the next render.
    deferred: Option<Deferred>,
    /// A schedule decision, applied on the next render (it needs a context).
    pending_alt: Option<bool>,
    /// Deltas seen, for the screenshot hook (it waits until rates have sorted the table).
    demo_deltas: u32,
    /// Blackbird's own rtorrent is being started or restarted (backlog-prod U2.1, U4.1).
    managed_starting: bool,
    pending_links: bool,
    /// Items given on the command line / by another instance, shown once connected.
    pending_add: Vec<AddItem>,
    splitter: Option<Splitter>,
    focus: FocusHandle,
    toast: Option<(SharedString, Instant, bool)>,
    frames: Option<FrameStats>,
    perf: Option<PerfRun>,
    _subscriptions: Vec<Subscription>,
}

impl Focusable for Shell {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Shell {
    pub fn new(
        config_path: PathBuf,
        state_path: PathBuf,
        state: UiState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut shell = Self::build(config_path, state_path, state, window, cx);
        shell.start(window, cx);
        shell
    }

    fn build(
        config_path: PathBuf,
        state_path: PathBuf,
        state: UiState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let store = Arc::new(RwLock::new(Store::default()));
        let mut state = state;
        if !state.remember_filter {
            state.filter = Filter::default();
        }
        let table = cx.new(|cx| {
            let mut t = TorrentTable::new(store.clone(), state.columns.clone(), state.sort, cx);
            t.freeze_on_hover = state.freeze_order_on_hover;
            t.row_height = if state.compact {
                COMPACT_ROW_HEIGHT
            } else {
                ROW_HEIGHT
            };
            t.model.faceted = state.faceted_counts;
            t.model.collapse_trackers = state.collapse_trackers;
            t.set_filter(state.filter.clone(), cx);
            t
        });
        let detail = cx.new(|cx| DetailPane::new(store.clone(), state.tab, cx));
        let query = state.filter.query.clone();
        let search = cx.new(|cx| {
            let mut f = TextField::new(cx)
                .with_placeholder("Filter by name")
                .with_leading_inset(14.0);
            f.set_value(query, cx);
            f
        });
        // Notification buttons (E25.6).
        let (notify_tx, notify_rx) = async_channel::unbounded::<crate::notify::Command>();
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(c) = notify_rx.recv().await {
                let done = this.update(cx, |this, cx| match c {
                    crate::notify::Command::Reveal(p) => cx.reveal_path(&p),
                    crate::notify::Command::Copy(text) => {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                        this.toast("Path copied", false);
                    }
                });
                if done.is_err() {
                    break;
                }
            }
        })
        .detach();
        // Tray menu clicks arrive here (E9.3); the icon itself starts with the engine.
        let (tray_tx, tray_rx) = async_channel::unbounded::<crate::tray::TrayCommand>();
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(c) = tray_rx.recv().await {
                if this
                    .update_in(cx, |this, window, cx| this.tray_command(c, window, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let search_stop = cx.focus_handle().tab_stop(true);
        let mut subs = vec![
            cx.on_focus(&search_stop, window, |this: &mut Self, window, cx| {
                window.focus(&this.search.focus_handle(cx), cx)
            }),
            cx.subscribe_in(&table, window, Self::on_table_event),
            cx.subscribe_in(&detail, window, Self::on_detail_event),
        ];
        subs.push(cx.subscribe(&search, |this, _, ev: &InputChanged, cx| {
            let mut f = this.state.filter.clone();
            f.query = ev.0.clone();
            this.set_filter(f, cx);
        }));
        subs.push(cx.observe_window_appearance(window, |this, window, cx| {
            if this.state.theme == ThemeChoice::System {
                let s = &this.state;
                theme::apply(
                    ThemeChoice::System,
                    s.accent,
                    s.tint,
                    window.appearance(),
                    cx,
                );
            }
        }));
        Shell {
            config_path,
            state_path,
            state,
            profile: None,
            engine: None,
            extraction: Default::default(),
            tasks: Default::default(),
            others: Vec::new(),
            server_order: Vec::new(),
            connection: None,
            global: GlobalStats::default(),
            stats: None,
            store,
            table,
            detail,
            detail_painted: None,
            stops: [(SharedString::from("search"), search_stop)]
                .into_iter()
                .collect(),
            search,
            dialog: None,
            menu: None,
            prompt: None,
            add: None,
            remove: None,
            settings: None,
            limits: None,
            crash: None,
            tray: None,
            popover: None,
            geoip_loaded: None,
            tray_tx,
            alt_reconcile: false,
            schedule_last: None,
            schedule_checked: None,
            incoming_seen: None,
            autotools: Default::default(),
            support_journal: Default::default(),
            support_probe: None,
            activity: Default::default(),
            rss: Default::default(),
            disk_space: Default::default(),
            weekly_applied: Default::default(),
            weekly_pending: Default::default(),
            watch: Default::default(),
            move_template: String::new(),
            notify_tx,
            pending_deletes: std::collections::HashMap::new(),
            wants_add: false,
            wants_pick: false,
            deferred: None,
            pending_alt: None,
            demo_deltas: 0,
            managed_starting: false,
            pending_links: false,
            pending_add: Vec::new(),
            splitter: None,
            focus: cx.focus_handle(),
            toast: None,
            frames: std::env::var_os("BLACKBIRD_FRAME_STATS").map(|_| FrameStats::default()),
            perf: PerfRun::from_env(),
            _subscriptions: subs,
        }
    }

    /// A shell over an existing store with no engine and no dialog (tests, previews).
    #[doc(hidden)]
    pub fn new_offline(
        store: Arc<RwLock<Store>>,
        state: UiState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let dir = std::env::temp_dir();
        let mut shell = Self::build(
            dir.join("blackbird-offline-config.toml"),
            dir.join("blackbird-offline-state.toml"),
            state,
            window,
            cx,
        );
        shell.store = store.clone();
        shell.detail.update(cx, |d, _| d.set_store(store.clone()));
        shell.table.update(cx, |t, cx| {
            t.phase = Phase::Ready;
            t.set_store(store, cx);
        });
        shell
    }

    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_rss();
        self.support_journal =
            support_view::Journal::open(self.state_path.with_extension("system-log"));
        self.support_journal.append(support_view::Entry::new(
            "Blackbird",
            "info",
            "",
            "Desktop started",
            "Blackbird desktop started.",
        ));

        self.announce_crash(window, cx);
        self.load_geoip(cx);
        if self.state.tray {
            self.tray = crate::tray::Tray::spawn(self.tray_tx.clone());
        }
        let shell = self;
        let config = Config::load(&shell.config_path).unwrap_or_else(|e| {
            shell.toast(format!("Could not read the config: {e}"), true);
            Config::default()
        });
        let password = |p: &Profile| {
            p.user
                .as_ref()
                .and_then(|_| KeyringStore.get(&p.name).ok().flatten())
        };
        match config.active_profile().cloned() {
            // Blackbird's own rtorrent: start it if it isn't running (after a reboot, U4.1).
            Some(p) if managed::is_managed(&p.url) => shell.run_managed(Some(p), window, cx),
            Some(p) => {
                let pw = password(&p);
                shell.connect(p, pw, cx);
            }
            // First run (backlog-prod U2.1): with rtorrent bundled and no other rtorrent on
            // this machine, start Blackbird's own and connect, no questions asked.
            None if blackbird_core::connect::detect_sockets()
                .iter()
                .all(|s| Some(s) == managed::socket().as_ref())
                && managed::find_binary().is_some() =>
            {
                shell.run_managed(None, window, cx)
            }
            // Otherwise ask how to reach rtorrent (plan E1.6 → E3.1).
            None => shell.show_connection_dialog(window, cx),
        }
        // The other servers marked "connect at launch" join in the background (E25.1).
        for p in config.profiles.iter().filter(|p| p.connect_at_launch) {
            let pw = password(p);
            shell.connect_background(p.clone(), pw, cx);
        }
    }

    /// Start Blackbird's own rtorrent if it isn't running, then connect to it: `profile` is its
    /// saved profile, or None on a first run, which saves one and makes it the default. If it
    /// can't start, say why, and on a first run open the Connect sheet instead.
    fn run_managed(
        &mut self,
        profile: Option<Profile>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let first_run = profile.is_none();
        let Some(profile) = profile.or_else(managed::profile) else {
            self.show_connection_dialog(window, cx);
            return;
        };
        self.managed_starting = true;
        self.connection = Some(ConnectionState::Connecting);
        let task = cx.background_spawn(async { managed::ensure_running(Duration::from_secs(15)) });
        let config_path = self.config_path.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.managed_starting = false;
                match result {
                    Ok(ensured) => {
                        if let Some(note) = moved_note(ensured) {
                            this.toast(note, false);
                        }
                        if first_run {
                            let mut config = Config::load(&config_path).unwrap_or_default();
                            config.upsert(profile.clone());
                            config.default_profile = Some(profile.name.clone());
                            if let Err(e) = config.save(&config_path) {
                                this.toast(format!("Could not save the profile: {e}"), true);
                            }
                        }
                        this.connect(profile, None, cx);
                    }
                    Err(e) => {
                        this.connection = None;
                        this.toast(format!("Couldn't start Blackbird's rtorrent: {e}"), true);
                        if first_run {
                            this.show_connection_dialog(window, cx);
                        } else {
                            this.connect(profile, None, cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The connection to Blackbird's own rtorrent dropped: if it has stopped (a crash, or it
    /// was killed), start it again; the engine reconnects on its next attempt (U4.1).
    fn restart_managed(&mut self, cx: &mut Context<Self>) {
        if self.managed_starting
            || !self
                .profile
                .as_ref()
                .is_some_and(|p| managed::is_managed(&p.url))
        {
            return;
        }
        self.managed_starting = true;
        let task = cx.background_spawn(async { managed::ensure_running(Duration::from_secs(15)) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.managed_starting = false;
                match result {
                    Ok(ensured @ managed::Ensured::Started { .. }) => this.toast(
                        moved_note(ensured)
                            .unwrap_or_else(|| "Restarted Blackbird's rtorrent".to_owned()),
                        false,
                    ),
                    Ok(managed::Ensured::Running) => {}
                    Err(e) => {
                        this.toast(format!("Couldn't restart Blackbird's rtorrent: {e}"), true)
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn toast(&mut self, text: impl Into<SharedString>, error: bool) {
        self.toast = Some((text.into(), Instant::now(), error));
    }

    /// Put `profile` in front: switch to it if it is already connected in the background,
    /// otherwise start (or restart) its engine. The server that was in front stays connected
    /// in the background if it connects at launch (E25.1).
    pub fn connect(&mut self, profile: Profile, password: Option<String>, cx: &mut Context<Self>) {
        if self.others.iter().any(|s| s.profile.name == profile.name) {
            self.switch_server(&profile.name, cx);
            return;
        }
        if let Some(old) = self.take_active() {
            if old.profile.connect_at_launch && old.profile.name != profile.name {
                old.engine.set_background(true);
                self.others.push(old);
            } else {
                self.tasks.remove(&old.profile.name);
            }
        }
        let handle = self.spawn_engine(&profile, password, cx);
        self.store = handle.store.clone();
        self.table.update(cx, |t, cx| {
            t.phase = Phase::Disconnected;
            t.set_store(handle.store.clone(), cx);
        });
        let paths = profile.local_paths();
        self.table.update(cx, |t, _| t.local_files = paths.any());
        self.detail.update(cx, |d, _| {
            d.set_store(handle.store.clone());
            d.engine = Some(handle.clone());
            d.paths = paths;
        });
        self.global = GlobalStats::default();
        self.stats = None;
        self.profile = Some(profile);
        self.engine = Some(handle);
        self.connection = Some(ConnectionState::Connecting);
        cx.notify();
    }

    fn on_engine_event(&mut self, ev: Event, cx: &mut Context<Self>) {
        match ev {
            Event::Connection(c) => {
                if let ConnectionState::Reconnecting { error, .. } = &c {
                    self.restart_managed(cx);
                    let server = self
                        .profile
                        .as_ref()
                        .map(|p| p.name.clone())
                        .unwrap_or_default();
                    let note = self.watch.lost(&server, error, &self.notify_prefs());
                    self.deliver(note.into_iter().collect());
                }
                if let ConnectionState::Connected(_) = &c {
                    self.alt_reconcile = true;
                    self.watch.connected();
                    // The move-on-complete folder, for "finished" notifications.
                    if let Some(e) = &self.engine {
                        e.send(Action::ReadDaemon, vec![]);
                    }
                    self.table.update(cx, |t, _| {
                        if t.phase == Phase::Disconnected {
                            t.phase = Phase::Loading;
                        }
                    });
                    if !self.pending_add.is_empty() {
                        self.wants_add = true;
                    }
                }
                self.connection = Some(c);
            }
            Event::Delta(d) => {
                self.table.update(cx, |t, cx| {
                    t.apply(&d, cx);
                    t.phase = Phase::Ready;
                });
                let notes = {
                    let store = self.store.clone();
                    let store = store.read().unwrap();
                    let (template, paths) = (self.move_template.clone(), self.local_paths());
                    let place =
                        |dir: &str, label: &str, _: &str| place(dir, label, &template, &paths);
                    let prefs = self.notify_prefs();
                    self.watch.delta(&store, &d, &prefs, &place)
                };
                self.deliver(notes);
                // The detail pane (and its speed chart) redraws at most once a second (E7.2).
                if self
                    .detail_painted
                    .is_none_or(|t| t.elapsed() >= Duration::from_secs(1))
                {
                    self.detail_painted = Some(Instant::now());
                    self.detail.update(cx, |_, cx| cx.notify());
                }
                // Dev hook for screenshots: run one row command on the first row once loaded.
                if let Some(cmd) = std::env::var("BLACKBIRD_DEMO_COMMAND").ok().filter(|_| {
                    self.demo_deltas += 1;
                    self.demo_deltas == 3
                }) {
                    self.table.update(cx, |t, cx| t.select_index(0, cx));
                    match cmd.as_str() {
                        "select" => {}
                        c if c.starts_with("app:") => {
                            self.deferred = Some(Deferred::Demo(c[4..].to_owned()))
                        }
                        c => self.run_command(c, cx),
                    }
                }
            }
            Event::Global(g) => {
                self.detail.update(cx, |d, _| d.global = g.clone());
                if let Some((s, _)) = &self.settings {
                    s.update(cx, |s, cx| s.set_global(g.clone(), cx));
                }
                self.global = g;
                self.reconcile_alt();
                self.update_tray();
                self.refresh_popover(cx);
            }
            Event::Activity(_) | Event::SupportLog { .. } | Event::SupportHooks { .. } => {}
            Event::Stats(s) => {
                self.check_schedule();
                self.stats = Some(s);
                self.table.update(cx, |t, _| {
                    if t.phase == Phase::Loading && s.torrents == 0 {
                        t.phase = Phase::Ready;
                    }
                });
            }
            Event::CommandDone { id, error } => {
                // Settings commands report next to their field instead of in a toast.
                if let Some((s, _)) = &self.settings
                    && s.read(cx).tracks(id)
                {
                    s.update(cx, |s, cx| s.done(id, error, cx));
                    return;
                }
                let paths = self.pending_deletes.remove(&id);
                match (error, paths) {
                    (Some(e), _) => self.toast(e, true),
                    (None, Some(paths)) => self.delete_data(paths, cx),
                    (None, None) => {}
                }
            }
            Event::Detail(d) => {
                if let blackbird_core::engine::Detail::Peers(_, peers) = &d
                    && peers.iter().any(|p| p.incoming)
                {
                    self.incoming_seen = Some(Instant::now());
                }
                self.detail.update(cx, |p, cx| p.apply(d, cx))
            }
            Event::Daemon(d) => {
                self.move_template = d.move_completed.clone();
                if let Some((s, _)) = &self.settings {
                    s.update(cx, |s, cx| s.set_daemon(d, cx));
                }
            }
        }
        cx.notify();
    }

    fn on_table_event(
        &mut self,
        _: &Entity<TorrentTable>,
        ev: &TableEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match ev {
            TableEvent::SelectionChanged => {
                let (focused, n) = {
                    let t = self.table.read(cx);
                    (t.focused(), t.model.selection.len())
                };
                self.detail.update(cx, |d, cx| d.set_focus(focused, n, cx));
            }
            TableEvent::LayoutChanged => {
                let t = self.table.read(cx);
                self.state.columns = t.layout.clone();
                self.state.sort = t.model.sort();
                self.state.freeze_order_on_hover = t.freeze_on_hover;
                self.save_state();
            }
            TableEvent::VisibleRows(rows) => {
                if let Some(e) = &self.engine {
                    e.set_visible(rows.clone());
                }
            }
            TableEvent::Command(id) => self.run_command(id, cx),
            TableEvent::AddFiles => self.wants_pick = true,
            TableEvent::QueueDrop { dragged, before } => {
                let selection = self.selection(cx);
                let targets = if selection.contains(dragged) {
                    selection
                } else {
                    vec![*dragged]
                };
                if let Some(e) = &self.engine {
                    e.send(Action::QueueMove(QueueMove::Before(Some(*before))), targets);
                }
            }
            TableEvent::AddLinks => self.pending_links = true,
            TableEvent::ClearFilter => {
                self.search.update(cx, |f, cx| f.set_value("", cx));
                self.set_filter(Filter::default(), cx);
            }
        }
        cx.notify();
    }

    /// Actions apply to selected rows that are visible under the current filter.
    fn selection(&self, cx: &App) -> Vec<InfoHash> {
        self.table
            .read(cx)
            .model
            .selected_visible(&self.store.read().unwrap())
    }

    fn set_filter(&mut self, filter: Filter, cx: &mut Context<Self>) {
        if filter == self.state.filter {
            return;
        }
        self.state.filter = filter.clone();
        self.table.update(cx, |t, cx| t.set_filter(filter, cx));
        self.save_state();
        cx.notify();
    }

    #[doc(hidden)]
    pub fn search_text(&self, cx: &App) -> String {
        self.search.read(cx).text().to_owned()
    }

    fn clear_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |f, cx| f.set_value("", cx));
        self.set_filter(Filter::default(), cx);
        window.focus(&self.table.focus_handle(cx), cx);
    }

    fn toggle_status(&mut self, s: Option<StatusFilter>, cx: &mut Context<Self>) {
        let mut f = self.state.filter.clone();
        f.status = if f.status == s { None } else { s };
        self.set_filter(f, cx);
    }

    fn toggle_category(&mut self, c: String, cx: &mut Context<Self>) {
        let mut f = self.state.filter.clone();
        f.category = if f.category.as_deref() == Some(c.as_str()) {
            None
        } else {
            Some(c)
        };
        self.set_filter(f, cx);
    }

    fn toggle_tracker(&mut self, t: TrackerFilter, cx: &mut Context<Self>) {
        let mut f = self.state.filter.clone();
        f.tracker = if f.tracker.as_ref() == Some(&t) {
            None
        } else {
            Some(t)
        };
        self.set_filter(f, cx);
    }

    fn send(&mut self, action: Action, cx: &mut Context<Self>) {
        let targets = self.selection(cx);
        if targets.is_empty() {
            return;
        }
        match &self.engine {
            Some(e) => {
                let profile = self
                    .profile
                    .as_ref()
                    .map(|p| p.name.as_str())
                    .unwrap_or_default();
                let verb = match &action {
                    Action::Start => "Start",
                    Action::Pause => "Pause",
                    Action::Stop => "Stop",
                    Action::Recheck => "Recheck",
                    Action::Reannounce => "Reannounce",
                    _ => "Torrent action",
                };
                let mut record = support_view::Entry::new(
                    "Audit",
                    "info",
                    profile,
                    "Desktop torrent command",
                    &format!("{verb} requested for {} torrent(s).", targets.len()),
                );
                if targets.len() == 1 {
                    record.hash = Some(targets[0].to_string());
                }
                self.support_journal.append(record);
                e.send(action, targets);
            }
            None => self.toast("Not connected", true),
        }
        cx.notify();
    }

    fn run_command(&mut self, id: &str, cx: &mut Context<Self>) {
        let first = self
            .table
            .read(cx)
            .focused()
            .or_else(|| self.selection(cx).first().copied());
        let copy = |text: String, cx: &mut Context<Self>| {
            cx.write_to_clipboard(ClipboardItem::new_string(text))
        };
        match id {
            "resume" => self.send(Action::Start, cx),
            "pause" => self.send(Action::Pause, cx),
            "stop" => self.send(Action::Stop, cx),
            "recheck" => self.send(Action::Recheck, cx),
            "reannounce" => self.send(Action::Reannounce, cx),
            "copy-hash" | "copy-name" | "copy-path" | "copy-magnet" => {
                let Some(h) = first else { return };
                let store = self.store.read().unwrap();
                let Some(row) = store.id(&h) else { return };
                let c = store.cold(row);
                let text = match id {
                    "copy-hash" => h.to_string(),
                    "copy-name" => c.name.to_string(),
                    "copy-path" => c.directory.to_string(),
                    _ => magnet(&h, &c.name, &c.trackers),
                };
                drop(store);
                copy(text, cx);
                self.toast("Copied", false);
            }
            "remove" => self.deferred = Some(Deferred::Remove(false)),
            "remove-data" => self.deferred = Some(Deferred::Remove(true)),
            "move" => self.deferred = Some(Deferred::Move),
            "extract" => {
                if let Some(hash) = first {
                    self.request_extraction(hash, Vec::new(), cx);
                }
            }
            "queue-top" => self.send(Action::QueueMove(QueueMove::Top), cx),
            "queue-up" => self.send(Action::QueueMove(QueueMove::Up), cx),
            "queue-down" => self.send(Action::QueueMove(QueueMove::Down), cx),
            "queue-bottom" => self.send(Action::QueueMove(QueueMove::Bottom), cx),
            "force" => {
                let all_forced = {
                    let store = self.store.read().unwrap();
                    self.selection(cx)
                        .iter()
                        .all(|h| store.id(h).is_some_and(|r| store.hot(r).has(flag::FORCED)))
                };
                self.send(Action::ForceStart(!all_forced), cx)
            }
            "limits" => self.deferred = Some(Deferred::Limits),
            "new-category" => self.deferred = Some(Deferred::NewCategory),
            cat if cat.starts_with("cat:") => {
                self.deferred = Some(Deferred::Category(cat[4..].to_owned()))
            }
            "open-folder" => {
                let Some(h) = first else { return };
                let dir = {
                    let store = self.store.read().unwrap();
                    store.id(&h).map(|r| store.cold(r).directory.to_string())
                };
                let local = dir.as_deref().and_then(|d| self.local_paths().to_local(d));
                match (dir, local) {
                    (_, Some(l)) if l.exists() => cx.reveal_path(&l),
                    (Some(d), _) => self.toast(format!("{d} isn't on this machine"), true),
                    _ => {}
                }
            }
            _ => self.toast("Not available yet", false),
        }
    }

    /// Whether the daemon's files are reachable here (enables "Open folder").
    pub fn local_files(&self) -> bool {
        self.profile.as_ref().is_some_and(|p| p.local_filesystem)
    }

    /// Closing the window should leave the app running in the tray (E25.4).
    pub fn keeps_running_in_tray(&self) -> bool {
        self.state.close_to_tray && self.tray.is_some()
    }

    /// How the front server's paths reach this machine (same machine or mapped, E25.3).
    pub fn local_paths(&self) -> blackbird_core::profile::LocalPaths {
        self.profile
            .as_ref()
            .map(|p| p.local_paths())
            .unwrap_or_default()
    }

    /// Every path local (same machine, or each one mapped): its local spelling.
    fn all_local(&self, paths: &[String]) -> Option<Vec<String>> {
        let lp = self.local_paths();
        paths
            .iter()
            .map(|p| lp.to_local(p).map(|l| l.to_string_lossy().into_owned()))
            .collect()
    }

    fn save_state(&self) {
        if let Err(e) = self.state.save(&self.state_path) {
            tracing::warn!("saving {}: {e}", self.state_path.display());
        }
    }

    /// Persist window geometry and everything else (on close and quit).
    pub fn save_window(&mut self, window: &Window) {
        let (bounds, maximized) = match window.window_bounds() {
            gpui::WindowBounds::Windowed(b) => (b, false),
            gpui::WindowBounds::Maximized(b) | gpui::WindowBounds::Fullscreen(b) => (b, true),
        };
        self.state.window = Some(state::WindowState {
            x: bounds.origin.x.into(),
            y: bounds.origin.y.into(),
            width: bounds.size.width.into(),
            height: bounds.size.height.into(),
            maximized,
        });
        self.save_state();
    }

    pub fn show_connection_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_connection_dialog_for(self.profile.clone(), window, cx);
    }

    /// The Connect sheet for `existing`, or for a new server.
    pub fn show_connection_dialog_for(
        &mut self,
        existing: Option<Profile>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let can_cancel = existing.is_some() || self.profile.is_some();
        let dialog = cx.new(|cx| {
            let mut d = ConnectDialog::new(existing, self.config_path.clone(), window, cx);
            d.allow_cancel(can_cancel);
            d
        });
        let sub = cx.subscribe_in(&dialog, window, |this, _, ev: &DialogEvent, window, cx| {
            match ev {
                DialogEvent::Connect(p, pw) => {
                    this.connect(p.clone(), pw.clone(), cx);
                    this.dialog = None;
                }
                DialogEvent::Cancel => this.dialog = None,
            }
            window.focus(&this.table.focus_handle(cx), cx);
            cx.notify();
        });
        self.dialog = Some((dialog, sub));
        cx.notify();
    }

    /// Show the Add dialog for `items` (Files) or an empty links box (Links).
    pub fn open_add(
        &mut self,
        mode: Mode,
        items: Vec<AddItem>,
        errors: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let config = Config::load(&self.config_path).unwrap_or_default();
        let (categories, existing, existing_trackers) = {
            let store = self.store.read().unwrap();
            // Trackers of the duplicates among the items, for "merge trackers".
            let existing_trackers = items
                .iter()
                .filter_map(|i| i.hash())
                .filter_map(|h| {
                    store.id(&h).map(|r| {
                        (
                            h,
                            store
                                .cold(r)
                                .trackers
                                .iter()
                                .map(|t| t.to_string())
                                .collect(),
                        )
                    })
                })
                .collect();
            let mut cats: Vec<String> = store
                .counts()
                .by_category
                .keys()
                .map(|c| c.to_string())
                .collect();
            cats.sort();
            (
                cats,
                store.ids().map(|id| store.cold(id).hash).collect(),
                existing_trackers,
            )
        };
        let ctx = AddContext {
            categories,
            category_paths: config.category_paths,
            existing,
            local: self.local_files(),
            default_category: self.state.filter.category.clone(),
            recent_paths: self.state.recent_paths.clone(),
            start: self.state.start_on_add,
            queue: self.state.queue.enabled,
            existing_trackers,
        };
        let dialog = cx.new(|cx| AddDialog::new(mode, items, errors, ctx, window, cx));
        let sub = cx.subscribe_in(&dialog, window, |this, _, ev: &AddEvent, window, cx| {
            if let AddEvent::MergeTrackers(merge) = ev
                && let Some(e) = &this.engine
            {
                let n: usize = merge.iter().map(|(_, t)| t.len()).sum();
                for (hash, urls) in merge {
                    // After the tiers rtorrent already has (tiers are 0-based and dense in practice).
                    let first = {
                        let store = this.store.read().unwrap();
                        store
                            .id(hash)
                            .map_or(0, |r| store.cold(r).trackers.len() as i64)
                    };
                    let urls = urls
                        .iter()
                        .enumerate()
                        .map(|(k, u)| (first + k as i64, u.clone()))
                        .collect();
                    e.send(Action::AddTrackers(urls), vec![*hash]);
                }
                this.toast(
                    format!("Adding {n} tracker{}", if n == 1 { "" } else { "s" }),
                    false,
                );
            }
            if let AddEvent::Add(requests, sources) = ev {
                if this.state.trash_torrent_files && this.engine.is_some() {
                    Self::trash_torrent_files(sources.clone(), cx);
                }
                let dir = requests
                    .iter()
                    .flat_map(|r| &r.options)
                    .find_map(|o| match o {
                        rtorrent_rpc::cmd::LoadOption::Directory(d) => Some(d.clone()),
                        _ => None,
                    });
                if let Some(d) = dir {
                    this.state.remember_path(&d);
                    this.save_state();
                }
                match &this.engine {
                    Some(e) => {
                        let n = requests.len();
                        for r in requests {
                            match &r.source {
                                // The client downloads .torrent links itself, so a remote
                                // daemon needs no internet access of its own (E6.2).
                                blackbird_core::AddSource::Uri { uri, .. }
                                    if uri.starts_with("http://")
                                        || uri.starts_with("https://") =>
                                {
                                    Self::fetch_and_add(r.clone(), cx)
                                }
                                _ => {
                                    e.send(Action::Add(r.clone()), vec![]);
                                }
                            }
                        }
                        this.toast(
                            format!("Adding {n} torrent{}", if n == 1 { "" } else { "s" }),
                            false,
                        );
                    }
                    None => this.toast("Not connected", true),
                }
            }
            this.add = None;
            window.focus(&this.table.focus_handle(cx), cx);
            cx.notify();
        });
        self.add = Some((dialog, sub));
        cx.notify();
    }

    /// Move added `.torrent` files to the trash (Preferences › Transfers, E25.4).
    fn trash_torrent_files(paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if paths.is_empty() {
            return;
        }
        cx.background_spawn(async move {
            if let Err(e) = trash::delete_all(&paths) {
                tracing::warn!("moving added .torrent files to the trash: {e}");
            }
        })
        .detach();
    }

    /// The last run crashed: say so once (E11.2).
    fn announce_crash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dir = crate::crash::dir();
        let reports = crate::crash::pending(&dir);
        let Some(newest) = reports.first().cloned() else {
            return;
        };
        crate::crash::mark_seen(&dir, &reports);
        let shown = dir
            .join("seen")
            .join(newest.file_name().unwrap_or_default());
        let notice = cx.new(|cx| crate::crash::CrashNotice::new(shown, cx));
        window.focus(&notice.focus_handle(cx), cx);
        let sub = cx.subscribe_in(
            &notice,
            window,
            |this, notice, ev: &crate::crash::NoticeEvent, window, cx| {
                if let crate::crash::NoticeEvent::ShowReport = ev {
                    cx.reveal_path(notice.read(cx).path());
                }
                this.crash = None;
                window.focus(&this.table.focus_handle(cx), cx);
                cx.notify();
            },
        );
        self.crash = Some((notice, sub));
    }

    /// Download a `.torrent` URL, then add it as raw data (E6.2).
    fn fetch_and_add(request: blackbird_core::AddRequest, cx: &mut Context<Self>) {
        let blackbird_core::AddSource::Uri { uri, .. } = request.source.clone() else {
            return;
        };
        let url = uri.clone();
        let task = cx.background_spawn(async move {
            let bytes = rtorrent_rpc::transport::http_get(&url, 16 << 20, Duration::from_secs(30))
                .await
                .map_err(|e| e.to_string())?;
            let info = blackbird_core::torrent::TorrentInfo::parse(&bytes)
                .map_err(|e| format!("not a .torrent file ({e})"))?;
            Ok::<_, String>((bytes, info.hash))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                match (result, &this.engine) {
                    (Ok((bytes, hash)), Some(e)) => {
                        e.send(
                            Action::Add(blackbird_core::AddRequest {
                                source: blackbird_core::AddSource::Torrent { bytes, hash },
                                ..request
                            }),
                            vec![],
                        );
                    }
                    (Ok(_), None) => this.toast("Not connected", true),
                    (Err(err), _) => this.toast(format!("Couldn't download {uri}: {err}"), true),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Ctrl+O: pick `.torrent` files, then show the Add dialog.
    pub fn pick_torrent_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Add".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = paths.await {
                let (items, errors) = load_files(&paths);
                let _ = this.update_in(cx, |this, window, cx| {
                    this.open_add(Mode::Files, items, errors, window, cx)
                });
            }
        })
        .detach();
    }

    /// Files dropped on the window (E6.3).
    fn dropped(
        &mut self,
        paths: &gpui::ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let torrents: Vec<PathBuf> = paths
            .paths()
            .iter()
            .filter(|p| {
                p.extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("torrent"))
            })
            .cloned()
            .collect();
        if torrents.is_empty() {
            self.toast("Drop .torrent files to add them", false);
            cx.notify();
            return;
        }
        let (items, errors) = load_files(&torrents);
        self.open_add(Mode::Files, items, errors, window, cx);
    }

    /// Queue items from the command line or another instance; shown once connected.
    /// Links and `.torrent` paths from the command line or a second launch.
    pub fn add_args(&mut self, args: &[String], cx: &mut Context<Self>) {
        let (items, errors) = crate::instance::items(args);
        if let Some(e) = errors.first() {
            let more = if errors.len() > 1 {
                format!(" (+{} more)", errors.len() - 1)
            } else {
                String::new()
            };
            self.toast(format!("{e}{more}"), true);
        }
        self.add_external(items, cx);
    }

    pub fn add_external(&mut self, items: Vec<AddItem>, cx: &mut Context<Self>) {
        if items.is_empty() {
            return;
        }
        self.pending_add.extend(items);
        if self.engine.is_some() {
            self.wants_add = true;
        }
        cx.notify();
    }

    /// Delete or ask to delete (E6.5). `with_data` always asks.
    pub fn request_remove(&mut self, with_data: bool, window: &mut Window, cx: &mut Context<Self>) {
        let targets = self.selection(cx);
        if targets.is_empty() || self.engine.is_none() {
            return;
        }
        if !with_data && !self.state.confirm_remove {
            self.remove_now(targets, false, cx);
            return;
        }
        let summary = self.remove_summary(&targets, with_data);
        let dialog = cx.new(|cx| RemoveDialog::new(summary, cx));
        let sub = cx.subscribe_in(&dialog, window, |this, _, ev: &RemoveEvent, window, cx| {
            if let Some((_, _, targets)) = this.remove.take()
                && let RemoveEvent::Confirm {
                    with_data,
                    dont_ask,
                } = ev
            {
                if *dont_ask {
                    this.state.confirm_remove = false;
                    this.save_state();
                }
                this.remove_now(targets, *with_data, cx);
            }
            this.remove = None;
            window.focus(&this.table.focus_handle(cx), cx);
            cx.notify();
        });
        window.focus(&dialog.focus_handle(cx), cx);
        self.remove = Some((dialog, sub, targets));
        cx.notify();
    }

    fn remove_summary(&self, targets: &[InfoHash], with_data: bool) -> RemoveSummary {
        let store = self.store.read().unwrap();
        let names = targets
            .iter()
            .filter_map(|h| store.id(h).map(|r| store.cold(r).name.to_string()))
            .collect();
        let plan = blackbird_core::paths::plan_delete(&store, targets, dirs::home_dir().as_deref());
        let paths: Vec<String> = plan.paths.iter().map(|(_, p)| p.clone()).collect();
        let local = self.all_local(&paths).is_some();
        let roots = self
            .profile
            .as_ref()
            .map(|p| p.download_roots.clone())
            .unwrap_or_default();
        let blocked = if !with_data || local {
            None
        } else if roots.is_empty() {
            Some("This profile has no download roots, so data on the daemon's machine can't be deleted. Remove the torrents only, or add download roots to the profile.".to_owned())
        } else {
            plan.paths
                .iter()
                .find(|(_, p)| !blackbird_core::paths::under_root(p, &roots))
                .map(|(_, p)| {
                    format!(
                        "{p} is outside this profile's download roots, so nothing will be deleted."
                    )
                })
        };
        RemoveSummary {
            names,
            with_data,
            paths: plan.paths.iter().map(|(_, p)| p.clone()).collect(),
            refused: plan.refused.iter().map(|(_, why)| why.clone()).collect(),
            total_bytes: plan.total_bytes,
            disposal: match (local, self.state.trash_on_delete) {
                (true, true) => "moved to the trash",
                (true, false) => "permanently deleted",
                (false, _) => "deleted on the daemon's machine",
            },
            blocked,
        }
    }

    fn remove_now(&mut self, targets: Vec<InfoHash>, with_data: bool, cx: &mut Context<Self>) {
        let Some(engine) = &self.engine else { return };
        let paths: Vec<String> = if with_data {
            let store = self.store.read().unwrap();
            blackbird_core::paths::plan_delete(&store, &targets, dirs::home_dir().as_deref())
                .paths
                .into_iter()
                .map(|(_, p)| p)
                .collect()
        } else {
            Vec::new()
        };
        self.table
            .update(cx, |t, cx| t.select_after_removal(&targets, cx));
        let id = engine.send(Action::Remove, targets);
        if with_data && !paths.is_empty() {
            self.pending_deletes.insert(id, paths);
        }
        cx.notify();
    }

    /// After rtorrent dropped the torrents: trash/delete locally, or ask the daemon.
    fn delete_data(&mut self, paths: Vec<String>, cx: &mut Context<Self>) {
        // Local, or every path mapped to a local mount (E25.3): trash or delete here.
        let Some(paths) = self.all_local(&paths) else {
            if let Some(e) = &self.engine {
                e.send(Action::DeleteRemote(paths), vec![]);
            }
            return;
        };
        let trash = self.state.trash_on_delete;
        let task = cx.background_spawn(async move {
            let existing: Vec<String> = paths
                .into_iter()
                .filter(|p| std::path::Path::new(p).exists())
                .collect();
            let n = existing.len();
            let result = if trash {
                trash::delete_all(&existing).map_err(|e| e.to_string())
            } else {
                existing.iter().try_for_each(|p| {
                    let path = std::path::Path::new(p);
                    if path.is_dir() {
                        std::fs::remove_dir_all(path)
                    } else {
                        std::fs::remove_file(path)
                    }
                    .map_err(|e| format!("{p}: {e}"))
                })
            };
            (n, result)
        });
        cx.spawn(async move |this, cx| {
            let (n, result) = task.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(()) => this.toast(
                        format!(
                            "{} {n} item{}",
                            if trash {
                                "Moved to the trash:"
                            } else {
                                "Deleted"
                            },
                            if n == 1 { "" } else { "s" }
                        ),
                        false,
                    ),
                    Err(e) => this.toast(format!("Couldn't delete the data: {e}"), true),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// (Re)open the peer-country database named in the settings (E7.3).
    fn load_geoip(&mut self, cx: &mut Context<Self>) {
        let path = self.state.geoip_db.trim().to_owned();
        let current = self.detail.read(cx).geoip.is_some();
        if path.is_empty() {
            if current {
                self.detail.update(cx, |d, cx| {
                    d.geoip = None;
                    cx.notify();
                });
            }
            return;
        }
        if self.geoip_loaded.as_deref() == Some(path.as_str()) {
            return;
        }
        self.geoip_loaded = Some(path.clone());
        match crate::geoip::GeoIp::open(std::path::Path::new(&path)) {
            Ok(g) => self.detail.update(cx, |d, cx| {
                d.geoip = Some(std::sync::Arc::new(g));
                cx.notify();
            }),
            Err(e) => self.toast(format!("Peer countries: {e}"), true),
        }
    }

    /// The busiest torrents now: name, progress, time left (or the upload rate), down rate.
    fn busiest(&self, n: usize) -> Vec<crate::tray_popover::ActiveRow> {
        let store = self.store.read().unwrap();
        let mut rows: Vec<_> = store
            .ids()
            .map(|id| (id, store.hot(id)))
            .filter(|(_, h)| h.down_rate > 0 || h.up_rate > 0)
            .collect();
        rows.sort_by_key(|(_, h)| std::cmp::Reverse(h.down_rate + h.up_rate));
        rows.into_iter()
            .take(n)
            .map(|(id, h)| crate::tray_popover::ActiveRow {
                name: store.cold(id).name.to_string(),
                progress: h.progress(),
                detail: if h.has(blackbird_core::store::flag::COMPLETE) {
                    format!("↑ {}", format::rate(h.up_rate))
                } else {
                    match h.eta_secs {
                        Some(s) => format!("{} left", format::eta(Some(s), false)),
                        None => format!("↓ {}", format::rate(h.down_rate)),
                    }
                },
                down: h.down_rate,
            })
            .collect()
    }

    fn popover_data(&self) -> crate::tray_popover::PopoverData {
        crate::tray_popover::PopoverData {
            server: self
                .profile
                .as_ref()
                .map(|p| p.name.clone())
                .unwrap_or_else(|| "Not connected".into()),
            connected: matches!(self.connection, Some(ConnectionState::Connected(_))),
            down: self.global.down_rate,
            up: self.global.up_rate,
            samples: self
                .engine
                .as_ref()
                .map(|e| e.history.lock().unwrap().global.samples().collect())
                .unwrap_or_default(),
            active: self.busiest(4),
            alt: self.state.alt.on,
        }
    }

    /// Open the popover by the tray icon, or close it if it is open (E25.5). Where the
    /// platform can't place it (no layer shell), show the main window instead.
    fn toggle_popover(&mut self, x: i32, y: i32, window: &mut Window, cx: &mut Context<Self>) {
        use crate::tray_popover::{HEIGHT, PopoverEvent, TrayPopover, WIDTH, placement};
        use gpui::{Bounds, WindowBounds, WindowOptions, point, size};
        if let Some((handle, _, _)) = self.popover.take() {
            let _ = handle.update(cx, |_, w, _| w.remove_window());
            return;
        }
        let screen = cx
            .primary_display()
            .map(|d| d.bounds())
            .unwrap_or(Bounds::new(
                point(px(0.), px(0.)),
                size(px(1920.), px(1080.)),
            ));
        let (sw, sh) = (f32::from(screen.size.width), f32::from(screen.size.height));
        let (top, right, m) = placement(x, y, sw, sh);
        let popover_size = size(px(WIDTH), px(HEIGHT));
        let wayland = cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_some();
        let kind = if wayland {
            #[cfg(target_os = "linux")]
            {
                use gpui::layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions};
                let mut anchor = if top { Anchor::TOP } else { Anchor::BOTTOM };
                anchor |= if right { Anchor::RIGHT } else { Anchor::LEFT };
                gpui::WindowKind::LayerShell(LayerShellOptions {
                    namespace: "blackbird-popover".into(),
                    layer: Layer::Overlay,
                    anchor,
                    exclusive_zone: None,
                    exclusive_edge: None,
                    margin: Some((px(m[0]), px(m[1]), px(m[2]), px(m[3]))),
                    keyboard_interactivity: KeyboardInteractivity::OnDemand,
                })
            }
            #[cfg(not(target_os = "linux"))]
            gpui::WindowKind::PopUp
        } else {
            gpui::WindowKind::PopUp
        };
        // X11 (and other platforms): an absolute position by the click.
        let origin = point(
            px(if right { sw - m[1] - WIDTH } else { m[3] }),
            px(if top { m[0] } else { sh - m[2] - HEIGHT }),
        );
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(origin, popover_size))),
            titlebar: None,
            focus: true,
            show: true,
            kind,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            window_background: gpui::WindowBackgroundAppearance::Transparent,
            app_id: Some("blackbird".into()),
            ..Default::default()
        };
        let data = self.popover_data();
        let opened = cx.open_window(options, |w, cx| cx.new(|cx| TrayPopover::new(data, w, cx)));
        match opened {
            Ok(handle) => {
                let Ok(view) = handle.entity(cx) else { return };
                let sub =
                    cx.subscribe_in(&view, window, |this, _, ev: &PopoverEvent, window, cx| {
                        match ev {
                            PopoverEvent::ToggleAlt => {
                                let on = !this.state.alt.on;
                                this.set_alt(on, cx);
                                this.update_tray();
                                return;
                            }
                            PopoverEvent::PauseAll => this.send_all(Action::Pause, cx),
                            PopoverEvent::Open => window.activate_window(),
                            PopoverEvent::Close => {}
                        }
                        if let Some((h, _, _)) = this.popover.take() {
                            let _ = h.update(cx, |_, w, _| w.remove_window());
                        }
                    });
                self.popover = Some((handle, view, sub));
            }
            Err(e) => {
                tracing::info!("tray popover unavailable ({e}); showing the window instead");
                window.activate_window();
            }
        }
    }

    /// Push fresh numbers into the open popover.
    fn refresh_popover(&self, cx: &mut Context<Self>) {
        if let Some((_, view, _)) = &self.popover {
            let data = self.popover_data();
            view.update(cx, |p, cx| p.set(data, cx));
        }
    }

    fn update_tray(&mut self) {
        let busiest = self.busiest(4);
        let state = crate::tray::TrayState {
            down: self.global.down_rate,
            up: self.global.up_rate,
            alt: self.state.alt.on,
            connected: matches!(self.connection, Some(ConnectionState::Connected(_))),
            rates: self.state.tray_rates,
            active: busiest
                .into_iter()
                .map(|r| (r.name, r.progress, r.detail))
                .collect(),
        };
        if let Some(t) = &mut self.tray {
            t.set(state);
        }
    }

    fn tray_command(
        &mut self,
        c: crate::tray::TrayCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::tray::TrayCommand;
        match c {
            TrayCommand::Show => window.activate_window(),
            TrayCommand::Popover { x, y } => self.toggle_popover(x, y, window, cx),
            TrayCommand::PauseAll => self.send_all(Action::Pause, cx),
            TrayCommand::ResumeAll => self.send_all(Action::Start, cx),
            TrayCommand::ToggleAlt => {
                let on = !self.state.alt.on;
                self.set_alt(on, cx);
                self.update_tray();
            }
            TrayCommand::Quit => self.close_for_quit(window),
        }
    }

    fn close_for_quit(&mut self, window: &mut Window) {
        self.save_window(window);
        // Explicit Quit bypasses close-to-tray, but still removes the window
        // before the application's window-closed observer stops the event loop.
        window.remove_window();
    }

    /// A dialog is up: Tab stays out of the main window behind it.
    fn modal_open(&self) -> bool {
        self.dialog.is_some()
            || self.prompt.is_some()
            || self.add.is_some()
            || self.remove.is_some()
            || self.settings.is_some()
            || self.limits.is_some()
            || self.crash.is_some()
    }

    // ------------------------------------------------------------------ M7: limits, settings

    fn send_all(&mut self, action: Action, cx: &mut Context<Self>) {
        let all: Vec<InfoHash> = {
            let store = self.store.read().unwrap();
            store.ids().map(|id| store.cold(id).hash).collect()
        };
        let n = all.len();
        match &self.engine {
            Some(e) if n > 0 => {
                let verb = if action == Action::Pause {
                    "Pausing"
                } else {
                    "Resuming"
                };
                e.send(action, all);
                self.toast(format!("{verb} all {n} torrents"), false);
            }
            Some(_) => {}
            None => self.toast("Not connected", true),
        }
        cx.notify();
    }

    /// Turn alternative limits on or off (E8.2): on saves the daemon's caps, off restores
    /// them exactly.
    fn set_alt(&mut self, on: bool, cx: &mut Context<Self>) {
        if on == self.state.alt.on {
            return;
        }
        let Some(e) = &self.engine else {
            self.toast("Not connected", true);
            return;
        };
        let (down, up) = if on {
            self.state.alt.saved = Some((self.global.down_limit, self.global.up_limit));
            (self.state.alt.down_kib * 1024, self.state.alt.up_kib * 1024)
        } else {
            self.state.alt.saved.take().unwrap_or((0, 0))
        };
        e.send(Action::SetGlobalLimits { down, up }, vec![]);
        self.state.alt.on = on;
        self.save_state();
        self.toast(
            if on {
                "Alternative limits on"
            } else {
                "Alternative limits off"
            },
            false,
        );
        cx.notify();
    }

    /// After connecting: if alt limits are on but the daemon lost them (it restarted, or
    /// someone changed them), put them back.
    fn reconcile_alt(&mut self) {
        if self.profile.as_ref().is_some_and(|p| {
            self.weekly_mode(&p.name) != blackbird_core::transfer_schedule::Mode::Legacy
                || self.state.weekly_normal.contains_key(&p.name)
        }) {
            return;
        }
        if !std::mem::take(&mut self.alt_reconcile) || !self.state.alt.on {
            return;
        }
        let want = (self.state.alt.down_kib * 1024, self.state.alt.up_kib * 1024);
        if (self.global.down_limit, self.global.up_limit) != want
            && let Some(e) = &self.engine
        {
            e.send(
                Action::SetGlobalLimits {
                    down: want.0,
                    up: want.1,
                },
                vec![],
            );
        }
    }

    /// The alt-limits schedule, checked every 30 s while the app runs. It acts only when its
    /// verdict changes, so a manual toggle inside the window sticks.
    fn check_schedule(&mut self) {
        if self.profile.as_ref().is_some_and(|p| {
            self.weekly_mode(&p.name) != blackbird_core::transfer_schedule::Mode::Legacy
                || self.state.weekly_normal.contains_key(&p.name)
        }) {
            self.schedule_last = None;
            return;
        }
        if !self.state.alt.schedule || self.engine.is_none() {
            self.schedule_last = None;
            return;
        }
        if self
            .schedule_checked
            .is_some_and(|t| t.elapsed() < Duration::from_secs(30))
        {
            return;
        }
        self.schedule_checked = Some(Instant::now());
        let now = jiff::Zoned::now();
        let weekday = now.weekday().to_monday_zero_offset() as usize;
        let minute = now.hour() as u32 * 60 + now.minute() as u32;
        let want = self.state.alt.scheduled(weekday, minute);
        if self.schedule_last != Some(want) {
            let first = self.schedule_last.is_none();
            self.schedule_last = Some(want);
            // On the first check only turn on (never undo a manual "on" at startup).
            if (!first || want) && want != self.state.alt.on {
                self.pending_alt = Some(want);
            }
        }
    }

    fn alt_button(&self, p: &Palette, connected: bool, cx: &mut Context<Self>) -> AnyElement {
        let on = self.state.alt.on;
        let hover = p.control_hover;
        let tip: SharedString = format!(
            "Alternative limits: ↓ {} ↑ {}  {}",
            format::rate(self.state.alt.down_kib * 1024),
            format::rate(self.state.alt.up_kib * 1024),
            keys("secondary-l")
        )
        .into();
        let ring = p.focus;
        div()
            .id("tb-alt")
            .debug_selector(|| "tb-alt".into())
            .when_some(
                self.stops.get("tb-alt").filter(|_| connected).cloned(),
                move |d, h| {
                    d.track_focus(&h)
                        .focus_visible(move |s| s.border_2().border_color(ring))
                },
            )
            .h(px(30.))
            .flex_none()
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(px(7.))
            .border_1()
            .border_color(if on { p.accent_bright } else { p.border })
            .text_size(px(12.))
            .when(on, |d| d.bg(p.accent).text_color(p.accent_text))
            .when(!on, move |d| {
                d.text_color(p.text_muted).hover(move |s| s.bg(hover))
            })
            .when(connected, |d| {
                d.cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.set_alt(!on, cx)))
            })
            .when(!connected, |d| d.opacity(0.4))
            .tooltip(move |_, cx| cx.new(|_| crate::ui::TooltipView(tip.clone())).into())
            .child(icon(
                "turtle",
                14.,
                if on { p.accent_bright } else { p.text_muted },
            ))
            .child(if on { "Limits on" } else { "Limits off" })
            .into_any_element()
    }

    fn open_gear_menu(
        &mut self,
        at: gpui::Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let has_sel = !self.table.read(cx).model.selection.is_empty();
        let connected = matches!(self.connection, Some(ConnectionState::Connected(_)));
        // v1's other toolbar actions live here now, with their shortcuts (E24.3).
        let items = vec![
            MenuItem::new("magnet", "Add magnet link…")
                .shortcut(keys("secondary-u"))
                .disabled(!connected),
            MenuItem::new("queue-up", "Move up in queue")
                .shortcut(keys("secondary-up"))
                .disabled(!(has_sel && connected)),
            MenuItem::new("queue-down", "Move down in queue")
                .shortcut(keys("secondary-down"))
                .disabled(!(has_sel && connected)),
            MenuItem::new("settings", "Settings…").shortcut(keys("secondary-,")),
            MenuItem::new("connection", "Connection…"),
            // Blackbird runs its own rtorrent; this is for a seedbox or an rtorrent of yours.
            MenuItem::new("connect-other", "Connect to another rtorrent…"),
            MenuItem::new("alt", "Alternative speed limits")
                .checked(self.state.alt.on)
                .shortcut(keys("secondary-l")),
            MenuItem::new("pause-all", "Pause all").shortcut(keys("secondary-alt-p")),
            MenuItem::new("resume-all", "Resume all").shortcut(keys("secondary-alt-r")),
        ];
        let menu = cx.new(|_| ContextMenu::controlled(items, true).anchor_at(at));
        let sub = cx.subscribe_in(&menu, window, |this, _, ev: &ItemSelected, window, cx| {
            this.menu = None;
            match ev.0.as_str() {
                "magnet" => this.open_add(Mode::Links, Vec::new(), Vec::new(), window, cx),
                "queue-up" => this.send(Action::QueueMove(QueueMove::Up), cx),
                "queue-down" => this.send(Action::QueueMove(QueueMove::Down), cx),
                "settings" => this.open_settings(window, cx),
                "connection" => this.show_connection_dialog(window, cx),
                "connect-other" => this.show_connection_dialog_for(None, window, cx),
                "alt" => {
                    let on = !this.state.alt.on;
                    this.set_alt(on, cx)
                }
                "pause-all" => this.send_all(Action::Pause, cx),
                "resume-all" => this.send_all(Action::Start, cx),
                _ => {}
            }
            cx.notify();
        });
        self.menu = Some((menu, sub));
        cx.notify();
    }

    /// The global limits popover (E8.1). While alt limits are on it edits those.
    pub fn global_limits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.engine.is_none() {
            return;
        }
        let alt = self.state.alt.on;
        let (down, up) = if alt {
            (self.state.alt.down_kib, self.state.alt.up_kib)
        } else {
            (self.global.down_limit / 1024, self.global.up_limit / 1024)
        };
        let title = if alt {
            "Alternative speed limits"
        } else {
            "Global speed limits"
        };
        let dialog = cx.new(|cx| {
            LimitsDialog::new(
                title,
                "Applies to the whole daemon. Empty means unlimited.",
                down,
                up,
                window,
                cx,
            )
        });
        let sub = cx.subscribe_in(
            &dialog,
            window,
            move |this, _, ev: &LimitsEvent, window, cx| {
                if let LimitsEvent::Apply { down_kib, up_kib } = ev
                    && let Some(e) = &this.engine
                {
                    if alt {
                        this.state.alt.down_kib = *down_kib;
                        this.state.alt.up_kib = *up_kib;
                        this.save_state();
                    }
                    e.send(
                        Action::SetGlobalLimits {
                            down: down_kib * 1024,
                            up: up_kib * 1024,
                        },
                        vec![],
                    );
                }
                this.limits = None;
                window.focus(&this.table.focus_handle(cx), cx);
                cx.notify();
            },
        );
        self.limits = Some((dialog, sub));
        cx.notify();
    }

    /// Context menu → Speed limits… (E8.3).
    fn torrent_limits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let targets = self.selection(cx);
        if targets.is_empty() || self.engine.is_none() {
            return;
        }
        let current = {
            let store = self.store.read().unwrap();
            targets
                .first()
                .and_then(|h| store.id(h))
                .and_then(|r| blackbird_core::engine::parse_throttle_group(&store.cold(r).throttle))
                .unwrap_or((0, 0))
        };
        let n = targets.len();
        let title = if n == 1 {
            "Speed limits".to_owned()
        } else {
            format!("Speed limits for {n} torrents")
        };
        let note = if self.global.down_limit == 0 && self.global.up_limit == 0 {
            "rtorrent only applies per-torrent limits while a global limit is set. Running torrents are paused for a moment to apply them."
        } else {
            "Running torrents are paused for a moment to apply them."
        };
        let dialog = cx.new(|cx| LimitsDialog::new(title, note, current.0, current.1, window, cx));
        let sub = cx.subscribe_in(
            &dialog,
            window,
            move |this, _, ev: &LimitsEvent, window, cx| {
                if let LimitsEvent::Apply { down_kib, up_kib } = ev
                    && let Some(e) = &this.engine
                {
                    e.send(
                        Action::SetTorrentLimits {
                            down_kib: *down_kib,
                            up_kib: *up_kib,
                        },
                        targets.clone(),
                    );
                }
                this.limits = None;
                window.focus(&this.table.focus_handle(cx), cx);
                cx.notify();
            },
        );
        self.limits = Some((dialog, sub));
        cx.notify();
    }

    pub fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let config = Config::load(&self.config_path).unwrap_or_default();
        let connected = matches!(self.connection, Some(ConnectionState::Connected(_)));
        let profile = self
            .profile
            .as_ref()
            .map(|p| p.name.clone())
            .unwrap_or_default();
        let servers = config
            .profiles
            .iter()
            .map(|p| crate::settings::ServerEntry {
                name: p.name.clone(),
                url: p.url.clone(),
                at_launch: p.connect_at_launch,
            })
            .collect();
        let settings = cx.new(|cx| {
            SettingsWindow::new(
                self.state.clone(),
                self.global.clone(),
                connected,
                profile,
                servers,
                config.category_paths,
                cx,
            )
        });
        window.focus(&settings.focus_handle(cx), cx);
        let sub = cx.subscribe_in(&settings, window, Self::on_settings_event);
        self.settings = Some((settings, sub));
        if let Some(e) = &self.engine {
            e.send(Action::ReadDaemon, vec![]);
        }
        cx.notify();
    }

    fn on_settings_event(
        &mut self,
        settings: &Entity<SettingsWindow>,
        ev: &SettingsEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match ev {
            SettingsEvent::Close => {
                self.settings = None;
                window.focus(&self.table.focus_handle(cx), cx);
            }
            SettingsEvent::EditServer(name) => {
                self.settings = None;
                let profile = Config::load(&self.config_path)
                    .ok()
                    .and_then(|c| c.profiles.into_iter().find(|p| &p.name == name));
                self.show_connection_dialog_for(profile, window, cx);
            }
            SettingsEvent::AddServer => {
                self.settings = None;
                self.show_connection_dialog_for(None, window, cx);
            }
            SettingsEvent::Edit(f) => {
                let look = (self.state.theme, self.state.accent, self.state.tint);
                let queue = self.state.queue.clone();
                let disk_was_enabled = self.state.notify_disk;
                f(&mut self.state);
                if self.state.notify_disk != disk_was_enabled {
                    self.disk_space.reset_all();
                    self.publish_disk_space(cx);
                    if let Some(server) = self.profile.as_ref().map(|p| p.name.clone()) {
                        self.tick_disk_space(&server, cx);
                    }
                }
                if self.state.queue != queue
                    && let Some(e) = &self.engine
                {
                    e.set_queue(self.state.queue.config());
                }
                if (self.state.theme, self.state.accent, self.state.tint) != look {
                    let s = &self.state;
                    theme::apply(s.theme, s.accent, s.tint, window.appearance(), cx);
                }
                let (faceted, collapse, freeze) = (
                    self.state.faceted_counts,
                    self.state.collapse_trackers,
                    self.state.freeze_order_on_hover,
                );
                let row_height = if self.state.compact {
                    COMPACT_ROW_HEIGHT
                } else {
                    ROW_HEIGHT
                };
                self.table.update(cx, |t, cx| {
                    t.freeze_on_hover = freeze;
                    if t.row_height != row_height {
                        t.row_height = row_height;
                        cx.notify();
                    }
                    if t.model.faceted != faceted || t.model.collapse_trackers != collapse {
                        t.model.faceted = faceted;
                        t.model.collapse_trackers = collapse;
                        t.rebuild(cx);
                    }
                });
                self.schedule_last = None;
                self.load_geoip(cx);
                if self.state.tray != self.tray.is_some() {
                    self.tray = if self.state.tray {
                        crate::tray::Tray::spawn(self.tray_tx.clone())
                    } else {
                        None
                    };
                    self.update_tray();
                }
                self.save_state();
            }
            SettingsEvent::Daemon { field, action } => match &self.engine {
                Some(e) => {
                    let id = e.send(action.clone(), vec![]);
                    let field = *field;
                    settings.update(cx, |s, _| s.track(id, field));
                }
                None => self.toast("Not connected", true),
            },
            SettingsEvent::RestartEngine => {
                if let Some(p) = self.profile.clone() {
                    let password = p
                        .user
                        .as_ref()
                        .and_then(|_| KeyringStore.get(&p.name).ok().flatten());
                    self.connect(p, password, cx);
                    self.toast("Reconnected with the new polling intervals", false);
                }
            }
            SettingsEvent::CategoryPaths(paths) => {
                let mut config = Config::load(&self.config_path).unwrap_or_default();
                config.category_paths = paths
                    .iter()
                    .filter(|(_, v)| !v.is_empty())
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                if let Err(e) = config.save(&self.config_path) {
                    self.toast(format!("Could not save: {e}"), true);
                }
            }
            SettingsEvent::ResetColumns => {
                self.table.update(cx, |t, cx| t.reset_columns(cx));
            }
            SettingsEvent::RefreshRSSStatus => self.publish_rss(cx),
            SettingsEvent::SaveRSSFeeds(feeds) => self.save_rss(feeds.clone(), cx),
            SettingsEvent::PreviewRSS(feed, request) => {
                self.preview_rss(feed.clone(), *request, cx)
            }
            SettingsEvent::CheckRSS(id) => self.check_rss(id, cx),
            SettingsEvent::RefreshDiskSpace => self.publish_disk_space(cx),
            SettingsEvent::SaveDiskSpace(server, config) => {
                self.save_disk_space(server, config.clone(), cx)
            }
            SettingsEvent::ReadActivity(server, query, revision) => {
                self.read_activity(server, query.clone(), *revision, cx)
            }
            SettingsEvent::ExportActivity(server, query) => {
                self.save_activity_csv(server, query.clone(), cx)
            }
            SettingsEvent::RefreshSupportLog => self.refresh_support_log(cx),
            SettingsEvent::CheckDiagnostics => self.check_support(cx),
            SettingsEvent::OpenSupportTorrent(server, hash) => {
                let hash = *hash;
                if self.profile.as_ref().is_none_or(|p| &p.name != server) {
                    self.switch_server(server, cx);
                }
                if self.profile.as_ref().is_some_and(|p| &p.name == server)
                    && self.store.read().unwrap().id(&hash).is_some()
                {
                    self.settings = None;
                    self.set_filter(Filter::default(), cx);
                    let store = self.store.clone();
                    self.table.update(cx, |table, cx| {
                        if let Some(index) = table.model.index_of(&store.read().unwrap(), &hash) {
                            table.select_index(index, cx);
                        }
                    });
                    window.focus(&self.table.focus_handle(cx), cx);
                    cx.notify();
                } else {
                    self.toast("This torrent is not in the connected library.", true);
                }
            }
            SettingsEvent::RetryExtraction(id) => self.retry_extraction(id, cx),
            SettingsEvent::TransferSchedule(server, schedule) => {
                self.state
                    .transfer_schedules
                    .insert(server.clone(), schedule.clone());
                let handle = if self.profile.as_ref().is_some_and(|p| &p.name == server) {
                    self.engine.as_ref()
                } else {
                    self.others
                        .iter()
                        .find(|s| &s.profile.name == server)
                        .map(|s| &s.engine)
                };
                if let Some(handle) = handle {
                    handle.set_transfer_schedule(Some(schedule.clone()));
                }
                self.weekly_applied.remove(server);
                self.save_state();
            }
        }
        cx.notify();
    }

    /// Desktop notifications for finished and failed torrents (E9.3).
    /// The notification preferences (Preferences › Notifications).
    pub(super) fn notify_prefs(&self) -> crate::notify::Prefs {
        let s = &self.state;
        crate::notify::Prefs {
            complete: s.notify_complete,
            errors: s.notify_errors,
            trackers: s.notify_trackers,
            connection: s.notify_connection,
            sound: s.notify_sound,
        }
    }

    pub(super) fn deliver(&self, notes: Vec<crate::notify::Note>) {
        crate::notify::deliver(notes, self.notify_prefs(), self.notify_tx.clone());
    }

    /// Every torrent currently labelled `category`.
    fn in_category(&self, category: &str) -> Vec<InfoHash> {
        let store = self.store.read().unwrap();
        store
            .ids()
            .filter(|id| *store.cold(*id).category == *category)
            .map(|id| store.cold(id).hash)
            .collect()
    }

    /// Label `targets`; when the category has a save path that some of them aren't in, offer
    /// to move them there (E6.7). `window` is `None` when no follow-up prompt is wanted.
    fn set_category(
        &mut self,
        category: String,
        targets: Vec<InfoHash>,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let Some(e) = &self.engine else { return };
        if targets.is_empty() {
            return;
        }
        e.send(Action::SetCategory(category.clone()), targets.clone());
        let path = Config::load(&self.config_path)
            .unwrap_or_default()
            .category_paths
            .get(&category)
            .cloned();
        let (Some(path), Some(window)) = (path, window) else {
            return;
        };
        let elsewhere: Vec<InfoHash> = {
            let store = self.store.read().unwrap();
            targets
                .into_iter()
                .filter(|h| {
                    store.id(h).is_some_and(|r| {
                        storage_dir(store.hot(r), store.cold(r)).trim_end_matches('/')
                            != path.trim_end_matches('/')
                    })
                })
                .collect()
        };
        if !elsewhere.is_empty() {
            self.prompt_move(
                elsewhere,
                Some(path),
                format!("Move to the {category} save path?"),
                window,
                cx,
            );
        }
    }

    /// Move storage for the selection (E6.6).
    pub fn request_move(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let targets = self.selection(cx);
        if targets.is_empty() || self.engine.is_none() {
            return;
        }
        let n = targets.len();
        let title = if n == 1 {
            "Move storage".to_owned()
        } else {
            format!("Move storage for {n} torrents")
        };
        self.prompt_move(targets, None, title, window, cx);
    }

    fn prompt_move(
        &mut self,
        targets: Vec<InfoHash>,
        to: Option<String>,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = to.unwrap_or_else(|| {
            let store = self.store.read().unwrap();
            targets
                .first()
                .and_then(|h| store.id(h))
                .map(|r| storage_dir(store.hot(r), store.cold(r)))
                .unwrap_or_default()
        });
        let detail = if self.local_files() {
            "The new save directory (the path as rtorrent sees it)."
        } else {
            "The new save directory on the daemon's machine. Moving data there needs it inside the profile's download roots."
        };
        let options = vec![
            ("Also move the existing data".into(), true),
            ("Recheck after moving".into(), false),
        ];
        self.open_prompt_with(
            title,
            detail,
            current,
            options,
            window,
            cx,
            move |this, to_dir, opts, cx| {
                this.move_storage(targets.clone(), to_dir, opts[0], opts[1], cx)
            },
        );
    }

    fn move_storage(
        &mut self,
        targets: Vec<InfoHash>,
        to_dir: String,
        move_data: bool,
        recheck: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(engine) = &self.engine else { return };
        if !to_dir.starts_with('/') {
            self.toast("Enter an absolute path", true);
            return;
        }
        let data = match (move_data, self.local_files()) {
            (false, _) => MoveData::Keep,
            (true, true) => MoveData::Local,
            (true, false) => {
                let roots = self
                    .profile
                    .as_ref()
                    .map(|p| p.download_roots.clone())
                    .unwrap_or_default();
                let inside = |p: &str| {
                    roots
                        .iter()
                        .any(|r| r.trim_end_matches('/') == p.trim_end_matches('/'))
                        || blackbird_core::paths::under_root(p, &roots)
                };
                let sources: Vec<String> = {
                    let store = self.store.read().unwrap();
                    targets
                        .iter()
                        .filter_map(|h| store.id(h))
                        .filter_map(|r| {
                            blackbird_core::paths::data_path(
                                &store.cold(r).directory,
                                &store.cold(r).name,
                                store.hot(r).has(flag::MULTI_FILE),
                            )
                        })
                        .collect()
                };
                if roots.is_empty() {
                    self.toast(
                        "This profile has no download roots, so data on the daemon can't be moved",
                        true,
                    );
                    return;
                }
                if let Some(bad) = std::iter::once(&to_dir)
                    .chain(&sources)
                    .find(|p| !inside(p))
                {
                    self.toast(
                        format!("{bad} is outside this profile's download roots"),
                        true,
                    );
                    return;
                }
                MoveData::Remote
            }
        };
        let n = targets.len();
        engine.send(
            Action::Move {
                to_dir: to_dir.clone(),
                data,
                recheck,
            },
            targets,
        );
        self.toast(
            format!(
                "Moving {n} torrent{} to {to_dir}",
                if n == 1 { "" } else { "s" }
            ),
            false,
        );
        cx.notify();
    }

    /// Dropping torrents on a category assigns it (E5.2).
    fn assign_category(&mut self, d: &TorrentDrag, category: String, cx: &mut Context<Self>) {
        let selection = self.selection(cx);
        let targets = if selection.contains(&d.hash) {
            selection
        } else {
            vec![d.hash]
        };
        let n = targets.len();
        if let Some(e) = &self.engine {
            e.send(Action::SetCategory(category.clone()), targets);
            let name = if category.is_empty() {
                "Uncategorized".to_owned()
            } else {
                category
            };
            self.toast(
                format!(
                    "Moved {n} torrent{} to {name}",
                    if n == 1 { "" } else { "s" }
                ),
                false,
            );
        }
        cx.notify();
    }

    fn category_menu(
        &mut self,
        category: String,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let config = Config::load(&self.config_path).unwrap_or_default();
        let path = config.category_paths.get(&category).cloned();
        let real = !category.is_empty();
        let items = vec![
            MenuItem::new("rename", "Rename…").disabled(!real),
            MenuItem::new("clear", "Remove category").disabled(!real),
            MenuItem::new(
                "path",
                match &path {
                    Some(p) => format!("Default save path: {p}…"),
                    None => "Set default save path…".to_owned(),
                },
            )
            .disabled(!real),
        ];
        let menu = cx.new(|_| ContextMenu::controlled(items, true).anchor_at(ev.position));
        let sub = cx.subscribe_in(&menu, window, move |this, _, ev: &ItemSelected, window, cx| {
            this.menu = None;
            match ev.0.as_str() {
                "rename" => {
                    let old = category.clone();
                    let detail = format!("Relabels every torrent in {old}.");
                    this.open_prompt("Rename category", detail, old.clone(), window, cx, move |this, new, cx| {
                        if new.is_empty() || new == old {
                            return;
                        }
                        let targets = this.in_category(&old);
                        if let Some(e) = &this.engine {
                            e.send(Action::SetCategory(new.clone()), targets);
                        }
                        let mut config = Config::load(&this.config_path).unwrap_or_default();
                        if let Some(p) = config.category_paths.remove(&old) {
                            config.category_paths.insert(new.clone(), p);
                            let _ = config.save(&this.config_path);
                        }
                        let mut f = this.state.filter.clone();
                        if f.category.as_deref() == Some(old.as_str()) {
                            f.category = Some(new);
                            this.set_filter(f, cx);
                        }
                    });
                }
                "clear" => {
                    let targets = this.in_category(&category);
                    if let Some(e) = &this.engine {
                        e.send(Action::SetCategory(String::new()), targets);
                    }
                }
                "path" => {
                    let cat = category.clone();
                    let current = path.clone().unwrap_or_default();
                    this.open_prompt(
                        format!("Default save path for {cat}"),
                        "New torrents in this category are saved here (the path as rtorrent sees it).",
                        current,
                        window,
                        cx,
                        move |this, value, _| {
                            let mut config = Config::load(&this.config_path).unwrap_or_default();
                            if value.is_empty() {
                                config.category_paths.remove(&cat);
                            } else {
                                config.category_paths.insert(cat.clone(), value);
                            }
                            if let Err(e) = config.save(&this.config_path) {
                                this.toast(format!("Could not save: {e}"), true);
                            }
                        },
                    );
                }
                _ => {}
            }
            cx.notify();
        });
        self.menu = Some((menu, sub));
        cx.notify();
    }

    fn open_prompt(
        &mut self,
        title: impl Into<SharedString>,
        detail: impl Into<SharedString>,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
        on_submit: impl Fn(&mut Self, String, &mut Context<Self>) + 'static,
    ) {
        self.open_prompt_with(
            title,
            detail,
            value,
            Vec::new(),
            window,
            cx,
            move |this, text, _, cx| on_submit(this, text, cx),
        );
    }

    /// A prompt with checkboxes under the field.
    #[allow(clippy::too_many_arguments)]
    fn open_prompt_with(
        &mut self,
        title: impl Into<SharedString>,
        detail: impl Into<SharedString>,
        value: String,
        options: Vec<(SharedString, bool)>,
        window: &mut Window,
        cx: &mut Context<Self>,
        on_submit: impl Fn(&mut Self, String, Vec<bool>, &mut Context<Self>) + 'static,
    ) {
        let (title, detail) = (title.into(), detail.into());
        let prompt =
            cx.new(|cx| Prompt::new(title, detail, value, window, cx).with_options(options));
        let sub = cx.subscribe_in(
            &prompt,
            window,
            move |this, _, ev: &PromptEvent, window, cx| {
                if let PromptEvent::Submit(text, opts) = ev {
                    on_submit(this, text.clone(), opts.clone(), cx);
                }
                this.prompt = None;
                window.focus(&this.table.focus_handle(cx), cx);
                cx.notify();
            },
        );
        self.prompt = Some((prompt, sub));
        cx.notify();
    }

    fn mouse_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = &self.splitter else { return };
        if ev.pressed_button != Some(MouseButton::Left) {
            self.splitter = None;
            self.save_state();
            return;
        }
        match *s {
            Splitter::Sidebar {
                start_x,
                start_width,
            } => {
                self.state.sidebar_width = (start_width + f32::from(ev.position.x - start_x))
                    .clamp(state::SIDEBAR_MIN, state::SIDEBAR_MAX);
            }
            Splitter::Inspector {
                start_x,
                start_width,
            } => {
                self.state.inspector_width = (start_width - f32::from(ev.position.x - start_x))
                    .clamp(state::INSPECTOR_MIN, state::INSPECTOR_MAX);
            }
        }
        cx.notify();
    }

    // ------------------------------------------------------------------ toolbar

    /// The 52 px toolbar (E24.3, frame 2a): the current view's title, the torrent actions,
    /// alternative limits, the rates, search, the menu and the inspector toggle.
    fn toolbar(&self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let has_sel = !self.table.read(cx).model.selection.is_empty();
        let connected = matches!(self.connection, Some(ConnectionState::Connected(_)));
        let can_act = has_sel && connected;
        let filter = &self.state.filter;
        let title: SharedString = match (&filter.status, &filter.category, &filter.tracker) {
            (Some(sf), _, _) => sf.label().into(),
            (None, Some(c), _) if c.is_empty() => "Unlabeled".into(),
            (None, Some(c), _) => c.clone().into(),
            (None, None, Some(TrackerFilter::Failing)) => "All trackers failing".into(),
            (None, None, Some(TrackerFilter::Group(g))) => g.clone().into(),
            (None, None, None) => "All torrents".into(),
        };
        let server = self
            .profile
            .as_ref()
            .map(|pr| pr.name.as_str())
            .unwrap_or("Not connected");
        let total = self.store.read().unwrap().len();
        let subtitle = format!(
            "{server} · {total} {}",
            if total == 1 { "torrent" } else { "torrents" }
        );
        let border = p.border;
        let pill = move || {
            div()
                .h(px(30.))
                .flex()
                .flex_none()
                .items_center()
                .rounded(px(7.))
                .border_1()
                .border_color(border)
        };
        let seg = |id: &'static str,
                   icon_name: &'static str,
                   label: &'static str,
                   tip: String,
                   color: Hsla,
                   enabled: bool,
                   on_click: ClickHandler| {
            tab_stop(
                icon_button(id, icon_name, label, tip, color, p, enabled, on_click)
                    .w(px(34.))
                    .h(px(28.))
                    .rounded(px(6.)),
                self.stops.get(id).filter(|_| enabled),
                p,
            )
        };
        let actions = pill()
            .p(px(1.))
            .gap(px(1.))
            .child(seg(
                "tb-add",
                "plus",
                "Add torrent file",
                format!("Add torrent file  {}", keys("secondary-o")),
                p.text,
                connected,
                Box::new(cx.listener(|this, _, window, cx| this.pick_torrent_files(window, cx))),
            ))
            .child(seg(
                "tb-resume",
                "play",
                "Resume selected",
                format!("Resume  {}", keys("secondary-r")),
                p.text,
                can_act,
                Box::new(cx.listener(|this, _, _, cx| this.send(Action::Start, cx))),
            ))
            .child(seg(
                "tb-pause",
                "pause",
                "Pause selected",
                format!("Pause  {}", keys("secondary-p")),
                p.text,
                can_act,
                Box::new(cx.listener(|this, _, _, cx| this.send(Action::Pause, cx))),
            ))
            .child(seg(
                "tb-remove",
                "delete",
                "Remove selected",
                format!(
                    "Remove  {}   ·   with data  {}",
                    keys("delete"),
                    keys("shift-delete")
                ),
                p.text,
                can_act,
                Box::new(cx.listener(|this, _, window, cx| this.request_remove(false, window, cx))),
            ));
        let rate_color = |c: Hsla| if connected { c } else { p.text_dim };
        let rates = numerals(pill())
            .id("tb-rates")
            .debug_selector(|| "tb-rates".into())
            .when_some(
                self.stops.get("tb-rates").filter(|_| connected).cloned(),
                |d, h| {
                    let ring = p.focus;
                    d.track_focus(&h)
                        .focus_visible(move |s| s.border_2().border_color(ring))
                },
            )
            .px(px(10.))
            .gap(px(12.))
            .text_size(px(12.))
            .cursor_pointer()
            .hover({
                let hover = p.control_hover;
                move |s| s.bg(hover)
            })
            .tooltip({
                let cap = |v: u64| {
                    if v == 0 {
                        "no cap".to_owned()
                    } else {
                        format::rate(v)
                    }
                };
                let tip: SharedString = format!(
                    "Speed limits: ↓ {} ↑ {}  ·  Session: ↓ {} ↑ {}",
                    cap(self.global.down_limit),
                    cap(self.global.up_limit),
                    format::bytes(self.global.down_total),
                    format::bytes(self.global.up_total)
                )
                .into();
                move |_, cx| cx.new(|_| crate::ui::TooltipView(tip.clone())).into()
            })
            .on_click(cx.listener(|this, _, window, cx| this.global_limits(window, cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(icon("triangle-down", 10., rate_color(p.rate_down)))
                    .child(format::rate(self.global.down_rate)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(icon("triangle-up", 10., rate_color(p.rate_up)))
                    .child(format::rate(self.global.up_rate)),
            );
        let has_selection = !self.table.read(cx).model.selection.is_empty();
        let inspector_on = self.state.detail_visible && has_selection;
        let inspector = tab_stop(
            icon_button(
                "tb-inspector",
                "info",
                "Inspector",
                if has_selection {
                    format!(
                        "{} inspector  {}",
                        if inspector_on { "Hide" } else { "Show" },
                        keys("secondary-i")
                    )
                } else {
                    "Select a torrent to show its details".into()
                },
                if inspector_on {
                    p.accent_text
                } else {
                    p.text_muted
                },
                p,
                has_selection,
                cx.listener(|this, _, _, cx| {
                    this.state.detail_visible = !this.state.detail_visible;
                    this.save_state();
                    cx.notify();
                }),
            )
            .size(px(30.))
            .rounded(px(7.))
            .border_1()
            .border_color(p.border)
            .when(inspector_on, |d| d.bg(p.accent)),
            self.stops.get("tb-inspector"),
            p,
        );
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .h(px(52.))
            .pl(px(16.))
            .pr(px(10.))
            .border_b_1()
            .border_color(p.border)
            // In panels the panel paints it, inside its rounded corners.
            .when(!p.panels, |d| d.bg(p.toolbar))
            .child(
                div()
                    .flex_1()
                    .min_w(px(80.))
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id("tb-title")
                            .debug_selector(|| "tb-title".into())
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(title),
                    )
                    .child(
                        numerals(div())
                            .text_size(px(11.))
                            .text_color(p.text_muted)
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(subtitle),
                    ),
            )
            .child(actions)
            .child(self.alt_button(p, connected, cx))
            .child(rates)
            .child(
                div()
                    .id("search-box")
                    // Tab lands here and hands focus to the field (E11.3).
                    .when_some(self.stops.get("search").cloned(), |d, h| d.track_focus(&h))
                    .key_context(FILTER_BOX)
                    .on_action(cx.listener(|this, _: &ClearFilter, window, cx| {
                        this.clear_filter(window, cx)
                    }))
                    .relative()
                    .flex_none()
                    .w(px(220.))
                    .child(self.search.clone())
                    .child(div().absolute().left(px(8.)).top(px(7.)).child(icon(
                        "search",
                        14.,
                        p.text_muted,
                    ))),
            )
            .child(tab_stop(
                icon_button(
                    "tb-settings",
                    "more",
                    "Menu",
                    format!(
                        "Menu: magnet links, queue, settings  {}",
                        keys("secondary-,")
                    ),
                    p.text_muted,
                    p,
                    true,
                    // Mouse or Enter/Space: open the menu where the click happened.
                    cx.listener(|this, ev: &gpui::ClickEvent, window, cx| {
                        this.open_gear_menu(ev.position(), window, cx)
                    }),
                )
                .size(px(30.))
                .rounded(px(7.)),
                self.stops.get("tb-settings"),
                p,
            ))
            .child(inspector)
    }

    // ------------------------------------------------------------------ sidebar

    /// The focus handle for Tab stop `id`, created on first use.
    fn ensure_stop(&mut self, id: impl Into<SharedString>, cx: &mut Context<Self>) {
        let id = id.into();
        self.stops
            .entry(id)
            .or_insert_with(|| cx.focus_handle().tab_stop(true));
    }

    /// Create the Tab stops the toolbar and sidebar will render this frame.
    fn ensure_stops(&mut self, cx: &mut Context<Self>) {
        for id in [
            "tb-add",
            "tb-resume",
            "tb-pause",
            "tb-remove",
            "tb-alt",
            "tb-rates",
            "search",
            "tb-settings",
            "tb-inspector",
            "st-all",
        ] {
            self.ensure_stop(id, cx);
        }
        let facets = self.table.read(cx).model.facets().clone();
        for s in StatusFilter::ALL {
            self.ensure_stop(format!("st-{s:?}"), cx);
        }
        self.ensure_stop("tr-toggle", cx);
        let others: Vec<String> = self.others.iter().map(|s| s.profile.name.clone()).collect();
        for name in others {
            self.ensure_stop(format!("srv-{name}"), cx);
        }
        for (name, _) in &facets.categories {
            self.ensure_stop(format!("cat-{name}"), cx);
        }
        for (group, _) in &facets.trackers {
            self.ensure_stop(format!("tr-{group}"), cx);
        }
        self.ensure_stop("tr-failing", cx);
    }

    // ------------------------------------------------------------------ detail pane

    fn on_detail_event(
        &mut self,
        _: &Entity<DetailPane>,
        ev: &DetailEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focused = self.table.read(cx).focused();
        match ev {
            DetailEvent::Dismiss => {
                self.table.update(cx, |table, cx| table.clear_selection(cx));
                window.focus(&self.table.focus_handle(cx), cx);
            }
            DetailEvent::TabChanged(tab) => {
                self.state.tab = *tab;
                self.save_state();
            }
            DetailEvent::Toast(text, error) => self.toast(text.clone(), *error),
            DetailEvent::Extract(hash, indexes) => {
                self.request_extraction(*hash, indexes.clone(), cx)
            }
            DetailEvent::AddTrackers => {
                let Some(h) = focused else { return };
                self.open_prompt(
                    "Add trackers",
                    "One or more announce URLs, separated by spaces. Each gets its own tier after the existing ones.",
                    String::new(),
                    window,
                    cx,
                    move |this, text, cx| {
                        let next = this.detail.read(cx).next_tier();
                        let urls: Vec<(i64, String)> = text.split_whitespace().enumerate().map(|(k, u)| (next + k as i64, u.to_owned())).collect();
                        if let (Some(e), false) = (&this.engine, urls.is_empty()) {
                            e.send(Action::AddTrackers(urls), vec![h]);
                        }
                    },
                );
            }
            DetailEvent::EditTracker { index, tier, url } => {
                let Some(h) = focused else { return };
                let (index, tier) = (*index, *tier);
                self.open_prompt(
                    "Edit tracker URL",
                    "rtorrent can't edit a tracker in place, so the old one is disabled and the new URL added in the same tier.",
                    url.clone(),
                    window,
                    cx,
                    move |this, new, _| {
                        if let (Some(e), false) = (&this.engine, new.is_empty()) {
                            e.send(Action::EnableTrackers(vec![index], false), vec![h]);
                            e.send(Action::AddTrackers(vec![(tier, new)]), vec![h]);
                        }
                    },
                );
            }
        }
        cx.notify();
    }

    // ------------------------------------------------------------------ status bar

    /// The status bar (E24.3, frame 2a): connection, transport and latency, and how many
    /// torrents are shown, then DHT, the port and the session's ratio.
    fn status_bar(&self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let (conn_color, conn_text): (Hsla, String) = match &self.connection {
            Some(ConnectionState::Connected(_)) => {
                let mut t = "Connected".to_owned();
                if let Some(transport) = self.profile.as_ref().map(|pr| transport(&pr.url)) {
                    t.push_str(" · ");
                    t.push_str(transport);
                }
                if let Some(l) = self.stats.and_then(|s| s.latency) {
                    t.push_str(&format!(" · {} ms", l.as_millis().max(1)));
                }
                (p.success, t)
            }
            Some(ConnectionState::Connecting) => (p.warning, "Connecting…".into()),
            Some(ConnectionState::Reconnecting {
                attempt, retry_in, ..
            }) => (
                p.warning,
                format!(
                    "Reconnecting… (attempt {attempt}, next in {}s)",
                    retry_in.as_secs()
                ),
            ),
            None => (p.danger, "Not connected".into()),
        };
        let version = match &self.connection {
            Some(ConnectionState::Connected(r)) => format!("rtorrent {}", r.client_version),
            _ => String::new(),
        };
        let total = self.store.read().unwrap().len();
        let shown = self.table.read(cx).model.len();
        let ratio = if self.global.down_total == 0 {
            "—".to_owned()
        } else {
            format!(
                "{:.2}",
                self.global.up_total as f64 / self.global.down_total as f64
            )
        };
        numerals(div())
            .flex_none()
            .flex()
            .items_center()
            .gap(px(18.))
            .h(px(28.))
            .px(px(14.))
            .border_t_1()
            .border_color(p.border)
            .when(!p.panels, |d| d.bg(p.toolbar))
            .text_color(p.text_muted)
            .text_size(px(11.))
            .overflow_hidden()
            .whitespace_nowrap()
            .child(
                div()
                    .id("status-connection")
                    .debug_selector(|| "status-connection".into())
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .cursor_pointer()
                    .tooltip(move |_, cx| {
                        cx.new(|_| crate::ui::TooltipView(version.clone().into()))
                            .into()
                    })
                    .on_click(
                        cx.listener(|this, _, window, cx| this.show_connection_dialog(window, cx)),
                    )
                    .child(dot(conn_color))
                    .child(conn_text),
            )
            .child(
                match (self.table.read(cx).phase, self.stats.map(|s| s.torrents)) {
                    // E4.6: the count arrives before the rows do.
                    (Phase::Loading, Some(n)) if n > 0 => format!("Loading {n} torrents…"),
                    (Phase::Loading, _) => "Loading torrents…".to_owned(),
                    _ => format!("{shown} of {total} shown"),
                },
            )
            .children(
                self.profile
                    .as_ref()
                    .and_then(|p| self.disk_space.warning(&p.name))
                    .map(|warning| {
                        div()
                            .id("status-disk-space")
                            .text_color(p.warning)
                            .cursor_pointer()
                            .tooltip(move |_, cx| {
                                cx.new(|_| crate::ui::TooltipView(warning.clone().into()))
                                    .into()
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_settings(window, cx);
                                if let Some((settings, _)) = &this.settings {
                                    settings.update(cx, |s, cx| {
                                        s.open_section_named("Notifications", cx)
                                    });
                                }
                            }))
                            .child("Low disk space")
                    }),
            )
            .children(
                self.stats
                    .filter(|s| s.backoff_level > 0)
                    .map(|s| format!("polling slowed ×{}", 1 << s.backoff_level)),
            )
            .children(
                self.frames
                    .as_ref()
                    .and_then(|f| f.p95())
                    .map(|d| format!("frame p95 {:.1} ms", d.as_secs_f64() * 1e3)),
            )
            .child(div().flex_1())
            .child(match self.global.dht_nodes {
                Some(n) => format!("DHT {} nodes", thousands(n)),
                None => "DHT off".into(),
            })
            .child(if self.global.listen_port > 0 {
                let open = self
                    .incoming_seen
                    .is_some_and(|t| t.elapsed() < Duration::from_secs(30 * 60));
                format!(
                    "Port {}{}",
                    self.global.listen_port,
                    if open { " open" } else { "" }
                )
            } else {
                "Port —".into()
            })
            .child(format!("Ratio {ratio}"))
    }
}

/// How a profile reaches rtorrent, for the status bar.
fn transport(url: &str) -> &'static str {
    match url.split_once("://").map(|(scheme, _)| scheme) {
        Some("scgi") => "SCGI/TCP",
        Some("unix") => "Unix socket",
        Some("http" | "https") => "HTTP XML-RPC",
        Some("ssh") => "SCGI over SSH",
        _ => "rtorrent",
    }
}

/// 1204 → "1,204".
fn thousands(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 { format!("-{out}") } else { out }
}

/// A finished download's location for its notification: move-on-complete's folder when
/// set, and the local spelling when this machine can reach it.
fn place(
    dir: &str,
    label: &str,
    template: &str,
    paths: &blackbird_core::profile::LocalPaths,
) -> crate::notify::Location {
    let daemon = crate::notify::final_dir(dir, label, template);
    crate::notify::Location {
        local: paths.to_local(&daemon),
        daemon,
    }
}

/// A magnet URI for copying.
fn magnet(hash: &InfoHash, name: &str, trackers: &[blackbird_core::store::Text]) -> String {
    let enc = |s: &str| {
        s.bytes()
            .map(|b| match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                    (b as char).to_string()
                }
                _ => format!("%{b:02X}"),
            })
            .collect::<String>()
    };
    let mut m = format!("magnet:?xt=urn:btih:{hash}&dn={}", enc(name));
    for t in trackers {
        m.push_str("&tr=");
        m.push_str(&enc(t));
    }
    m
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure_stops(cx);
        if let Some(run) = &mut self.perf {
            window.request_animation_frame();
            let now = Instant::now();
            if let Some(l) = run.last.replace(now)
                && l >= run.from
            {
                run.all.push(now - l);
            }
            if now >= run.next_sort {
                const COLUMNS: [ColumnId; 4] = [
                    ColumnId::Down,
                    ColumnId::Name,
                    ColumnId::Size,
                    ColumnId::Progress,
                ];
                let col = COLUMNS[run.sorts % COLUMNS.len()];
                run.sorts += 1;
                run.next_sort = now + Duration::from_secs(5);
                self.table.update(cx, |t, cx| t.sort_column(col, cx));
            }
            if now >= run.until {
                let mut v = std::mem::take(&mut run.all);
                v.sort();
                let pct = |p: f64| {
                    v.get(((v.len() as f64 * p) as usize).min(v.len().saturating_sub(1)))
                        .map_or(f64::NAN, |d| d.as_secs_f64() * 1e3)
                };
                let (p50, p95, p99, max) = (pct(0.5), pct(0.95), pct(0.99), pct(1.0));
                let torrents = self.store.read().unwrap().len();
                let pass = p95 <= 8.0 && p99 <= 16.0;
                println!(
                    "perf run: {} frames, {} sorts, {torrents} torrents: p50 {p50:.2} ms, p95 {p95:.2} ms, p99 {p99:.2} ms, max {max:.2} ms; NFR-2 (p95 ≤ 8, p99 ≤ 16) {}",
                    v.len(),
                    run.sorts,
                    if pass { "met" } else { "MISSED" }
                );
                std::process::exit(if pass { 0 } else { 1 });
            }
        }
        if let Some(f) = &mut self.frames {
            f.tick();
            window.request_animation_frame();
            // Benchmark runs print percentiles every 240 frames to stderr.
            if f.intervals.len() == 240 && f.last.is_some() {
                let ms = |d: Option<Duration>| d.map_or(f64::NAN, |d| d.as_secs_f64() * 1e3);
                eprintln!(
                    "frame interval over 240 frames: p50 {:.2} ms, p95 {:.2} ms, p99 {:.2} ms, max {:.2} ms ({} torrents)",
                    ms(f.percentile(0.5)),
                    ms(f.percentile(0.95)),
                    ms(f.percentile(0.99)),
                    ms(f.percentile(1.0)),
                    self.store.read().unwrap().len()
                );
                f.intervals.clear();
            }
        }
        if self
            .toast
            .as_ref()
            .is_some_and(|(_, t, _)| t.elapsed() > Duration::from_secs(4))
        {
            self.toast = None;
        }
        if let Some(on) = self.pending_alt.take() {
            self.set_alt(on, cx);
        }
        match self.deferred.take() {
            Some(Deferred::Remove(with_data)) => self.request_remove(with_data, window, cx),
            Some(Deferred::Move) => self.request_move(window, cx),
            Some(Deferred::Limits) => self.torrent_limits(window, cx),
            Some(Deferred::Demo(what)) => match what.split_once(':') {
                Some(("settings", section)) => {
                    self.open_settings(window, cx);
                    if let Some((s, _)) = &self.settings {
                        s.update(cx, |s, cx| s.open_section_named(section, cx));
                    }
                }
                Some(("server", name)) => self.switch_server(name, cx),
                Some(("popover", at)) => {
                    let (x, y) = at.split_once(',').unwrap_or(("0", "0"));
                    let (x, y) = (x.parse().unwrap_or(0), y.parse().unwrap_or(0));
                    self.toggle_popover(x, y, window, cx);
                }
                Some(("connection", t)) => {
                    self.show_connection_dialog(window, cx);
                    let t = match t {
                        "ssh" => Some(ConnectTransport::Ssh),
                        "tcp" => Some(ConnectTransport::Tcp),
                        "unix" => Some(ConnectTransport::Unix),
                        "http" => Some(ConnectTransport::Http),
                        _ => None,
                    };
                    if let (Some((d, _)), Some(t)) = (&self.dialog, t) {
                        d.update(cx, |d, cx| d.set_transport(t, cx));
                    }
                }
                _ if what == "connection" => self.show_connection_dialog(window, cx),
                Some(("tab", name)) => {
                    if let Some(tab) = Tab::ALL.into_iter().find(|t| t.label() == name) {
                        self.detail.update(cx, |d, cx| d.show_tab(tab, cx));
                    }
                }
                _ if what == "global-limits" => self.global_limits(window, cx),
                _ if what == "alt" => self.set_alt(true, cx),
                // Checks the crash reporter end to end (E11.2).
                _ if what == "panic" => panic!("BLACKBIRD_DEMO_COMMAND asked for a panic"),
                _ => {}
            },
            Some(Deferred::NewCategory) => self.open_prompt(
                "New category",
                "Label the selected torrents.",
                String::new(),
                window,
                cx,
                |this, name, cx| {
                    if !name.is_empty() {
                        let targets = this.selection(cx);
                        this.set_category(name, targets, None, cx);
                    }
                },
            ),
            Some(Deferred::Category(name)) => {
                let targets = self.selection(cx);
                self.set_category(name, targets, Some(window), cx);
            }
            None => {}
        }
        if std::mem::take(&mut self.wants_pick) {
            self.pick_torrent_files(window, cx);
        }
        if std::mem::take(&mut self.pending_links) {
            self.open_add(Mode::Links, Vec::new(), Vec::new(), window, cx);
        }
        if self.wants_add && self.add.is_none() {
            self.wants_add = false;
            let items = std::mem::take(&mut self.pending_add);
            self.open_add(Mode::Files, items, Vec::new(), window, cx);
        }
        let p = palette(cx);
        let border = p.border;
        let accent = p.accent_bright;
        // Frame 2a: the source list runs the full height on the left; the toolbar, table,
        // detail pane and status bar share the column to its right.
        let mut side = Vec::new();
        if self.state.sidebar_visible {
            side.push(self.source_list(&p, cx).into_any_element());
            side.push(
                div()
                    .id("split-sidebar")
                    .w(px(4.))
                    .flex_none()
                    .h_full()
                    // In panels the panel's own edge divides; the handle is the gap's.
                    .when(!p.panels, |d| d.border_l_1().border_color(border))
                    .cursor_col_resize()
                    .hover(move |s| s.bg(accent))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, ev: &MouseDownEvent, _, _| {
                            this.splitter = Some(Splitter::Sidebar {
                                start_x: ev.position.x,
                                start_width: this.state.sidebar_width,
                            });
                        }),
                    )
                    .into_any_element(),
            );
        }
        let mut body = div()
            .flex()
            .flex_1()
            .min_h_0()
            .child(div().flex_1().min_w_0().h_full().child(self.table.clone()));
        // The inspector (E24.5): right of the table, under the toolbar.
        if self.state.detail_visible && !self.table.read(cx).model.selection.is_empty() {
            body = body
                .child(
                    div()
                        .id("split-inspector")
                        .w(px(4.))
                        .flex_none()
                        .h_full()
                        .border_l_1()
                        .border_color(border)
                        .cursor_col_resize()
                        .hover(move |s| s.bg(accent))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, ev: &MouseDownEvent, _, _| {
                                this.splitter = Some(Splitter::Inspector {
                                    start_x: ev.position.x,
                                    start_width: this.state.inspector_width,
                                });
                            }),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .w(px(self.state.inspector_width))
                        .h_full()
                        .child(
                            // Cached: it repaints only when notified (at most once a second
                            // for engine updates, E7.2), not with every shell render.
                            self.detail
                                .clone()
                                .cached(gpui::StyleRefinement::default().size_full()),
                        ),
                );
        }
        // XXplorer Dark: the content in a rounded panel set into the window.
        let gap = px(crate::theme::PANEL_GAP);
        let mut main = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .when(!p.panels, |d| d.h_full())
            .when(p.panels, |d| {
                d.my(gap)
                    .mr(gap)
                    .when(!self.state.sidebar_visible, |d| d.ml(gap))
                    .rounded(px(crate::theme::PANEL_RADIUS))
                    .border_1()
                    .border_color(p.border)
                    .bg(p.background)
                    .overflow_hidden()
            })
            .child(self.toolbar(&p, cx))
            .child(body);

        let mut root = div()
            .id("shell")
            .key_context(WINDOW)
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .flex()
            .font_family(SANS)
            .font_features(crate::ui::tabular())
            .text_size(px(12.))
            .bg(if p.panels { p.sidebar } else { p.background })
            .text_color(p.text)
            .on_action(cx.listener(|this, _: &Resume, _, cx| this.send(Action::Start, cx)))
            .on_action(cx.listener(|this, _: &Pause, _, cx| this.send(Action::Pause, cx)))
            .on_action(cx.listener(|this, _: &Stop, _, cx| this.send(Action::Stop, cx)))
            .on_action(cx.listener(|this, _: &Recheck, _, cx| this.send(Action::Recheck, cx)))
            .on_action(cx.listener(|this, _: &Reannounce, _, cx| this.send(Action::Reannounce, cx)))
            .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| {
                this.state.sidebar_visible = !this.state.sidebar_visible;
                this.save_state();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleDetails, _, cx| {
                this.state.detail_visible = !this.state.detail_visible;
                this.save_state();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ShowConnection, window, cx| {
                this.show_connection_dialog(window, cx)
            }))
            .on_action(cx.listener(|this, _: &FocusFilter, window, cx| {
                window.focus(&this.search.focus_handle(cx), cx);
            }))
            .on_action(
                cx.listener(|this, _: &AddTorrent, window, cx| this.pick_torrent_files(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &Remove, window, cx| this.request_remove(false, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &OpenSettings, window, cx| this.open_settings(window, cx)),
            )
            .on_action(cx.listener(|this, _: &FocusNext, window, cx| {
                if !this.modal_open() {
                    window.focus_next(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &FocusPrevious, window, cx| {
                if !this.modal_open() {
                    window.focus_prev(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &PauseAll, _, cx| this.send_all(Action::Pause, cx)))
            .on_action(cx.listener(|this, _: &QueueUp, _, cx| {
                this.send(Action::QueueMove(QueueMove::Up), cx)
            }))
            .on_action(cx.listener(|this, _: &QueueDown, _, cx| {
                this.send(Action::QueueMove(QueueMove::Down), cx)
            }))
            .on_action(cx.listener(|this, _: &ResumeAll, _, cx| this.send_all(Action::Start, cx)))
            .on_action(cx.listener(|this, _: &ToggleAltLimits, _, cx| {
                let on = !this.state.alt.on;
                this.set_alt(on, cx)
            }))
            .on_action(cx.listener(|this, _: &RemoveWithData, window, cx| {
                this.request_remove(true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &AddMagnet, window, cx| {
                this.open_add(Mode::Links, Vec::new(), Vec::new(), window, cx)
            }))
            .drag_over::<gpui::ExternalPaths>({
                let accent = p.accent_bright;
                move |s, _, _, _| s.border_2().border_color(accent)
            })
            .on_drop(
                cx.listener(|this, paths: &gpui::ExternalPaths, window, cx| {
                    this.dropped(paths, window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &Quit, window, _| this.close_for_quit(window)))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| {
                    if this.splitter.take().is_some() {
                        this.save_state();
                    }
                }),
            )
            .children(side);
        main = main.child(self.status_bar(&p, cx));
        root = root.child(main);
        if let Some((text, _, error)) = &self.toast {
            root = root.child(
                div()
                    .absolute()
                    .bottom(px(36.))
                    .right(px(16.))
                    .max_w(px(480.))
                    .px(px(12.))
                    .py(px(8.))
                    .rounded(px(6.))
                    .bg(p.surface)
                    .border_1()
                    .border_color(if *error { p.danger } else { p.border })
                    .text_color(if *error { p.danger } else { p.text })
                    .child(text.clone()),
            );
        }
        if let Some((d, _)) = &self.dialog {
            root = root.child(d.clone());
        }
        if let Some((pr, _)) = &self.prompt {
            root = root.child(pr.clone());
        }
        if let Some((a, _)) = &self.add {
            root = root.child(a.clone());
        }
        if let Some((r, _, _)) = &self.remove {
            root = root.child(r.clone());
        }
        if let Some((l, _)) = &self.limits {
            root = root.child(l.clone());
        }
        if let Some((st, _)) = &self.settings {
            root = root.child(st.clone());
        }
        if let Some((c, _)) = &self.crash {
            root = root.child(c.clone());
        }
        if let Some((m, _)) = &self.menu {
            root = root.child(m.clone());
        }
        root
    }
}

/// A context-menu command waiting for the next render, where the window is available.
enum Deferred {
    Remove(bool),
    Move,
    Limits,
    /// The screenshot hook's app-level commands (`BLACKBIRD_DEMO_COMMAND=app:…`).
    Demo(String),
    NewCategory,
    Category(String),
}

/// The directory a torrent's data sits in (its save directory, before rtorrent appends the
/// name of a multi-file torrent).
fn storage_dir(h: &blackbird_core::store::Hot, c: &blackbird_core::store::Cold) -> String {
    let dir = c.directory.trim_end_matches('/');
    if h.has(flag::MULTI_FILE) {
        std::path::Path::new(dir)
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default()
    } else {
        dir.to_owned()
    }
}

/// What to tell the user when Blackbird's rtorrent had to leave its peer port (U2.4).
fn moved_note(ensured: managed::Ensured) -> Option<String> {
    match ensured {
        managed::Ensured::Started {
            port,
            moved_from: Some(from),
            ..
        } => Some(format!(
            "Port {from} is used by another program; Blackbird's rtorrent listens on {port} instead"
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_bar_words() {
        assert_eq!(transport("scgi://127.0.0.1:5000"), "SCGI/TCP");
        assert_eq!(transport("unix:///run/rtorrent.sock"), "Unix socket");
        assert_eq!(transport("https://seedbox/RPC2"), "HTTP XML-RPC");
        assert_eq!(thousands(1204), "1,204");
        assert_eq!(thousands(412), "412");
        assert_eq!(thousands(1_234_567), "1,234,567");
    }

    #[test]
    fn magnet_links() {
        let h: InfoHash = "0123456789ABCDEF0123456789ABCDEF01234567".parse().unwrap();
        let m = magnet(
            &h,
            "a b/c",
            &[std::sync::Arc::from("udp://t.example:1337/announce")],
        );
        assert_eq!(
            m,
            "magnet:?xt=urn:btih:0123456789ABCDEF0123456789ABCDEF01234567&dn=a%20b%2Fc&tr=udp%3A%2F%2Ft.example%3A1337%2Fannounce"
        );
    }
}
