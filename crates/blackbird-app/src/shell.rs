//! The main window (plan E3.1): toolbar, filter sidebar, torrent table, detail pane and
//! status bar, wired to the polling engine.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use blackbird_core::Status;
use blackbird_core::engine::{ConnectionState, GlobalStats, MoveData, PollStats};
use blackbird_core::format;
use blackbird_core::profile::KeyringStore;
use blackbird_core::store::flag;
use blackbird_core::{
    Action, Config, EngineHandle, Event, InfoHash, Profile, SecretStore, Store, engine,
};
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
use crate::connect_dialog::{ConnectDialog, DialogEvent};
use crate::detail::{DetailEvent, DetailPane};
use crate::limits_dialog::{LimitsDialog, LimitsEvent};
use crate::prompt::{Prompt, PromptEvent};
use crate::remove_dialog::{RemoveDialog, RemoveEvent, RemoveSummary};
use crate::settings::{SettingsEvent, SettingsWindow};
use crate::state::{self, UiState};
use crate::table::columns::ColumnId;
use crate::table::filter::{Filter, StatusFilter, TrackerFilter};
use crate::table::view::{
    COMPACT_ROW_HEIGHT, Phase, ROW_HEIGHT, TableEvent, TorrentDrag, TorrentTable,
};
use crate::theme::{self, AppTheme, Palette, ThemeChoice, palette};
use crate::ui::{dot, icon, icon_button, label, numerals, status_color, tab_stop};
use blackbird_core::queue::QueueMove;

enum Splitter {
    Sidebar { start_x: Pixels, start_width: f32 },
    Details { start_y: Pixels, start_height: f32 },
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
    events_task: Option<Task<()>>,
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
    /// The country database currently open.
    geoip_loaded: Option<String>,
    tray_tx: async_channel::Sender<crate::tray::TrayCommand>,
    /// Alt limits must be checked against the daemon after (re)connecting (E8.2).
    alt_reconcile: bool,
    /// The schedule's last verdict; it only acts when that changes (E8.2).
    schedule_last: Option<bool>,
    schedule_checked: Option<Instant>,
    /// When a peer last connected to us (seen in the Peers tab), for "port open" (E9.2).
    incoming_seen: Option<Instant>,
    /// Notifications wait until the first sync has settled.
    notify_after: Option<Instant>,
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
                theme::apply(ThemeChoice::System, window.appearance(), cx);
            }
        }));
        Shell {
            config_path,
            state_path,
            state,
            profile: None,
            engine: None,
            events_task: None,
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
            geoip_loaded: None,
            tray_tx,
            alt_reconcile: false,
            schedule_last: None,
            schedule_checked: None,
            incoming_seen: None,
            notify_after: None,
            pending_deletes: std::collections::HashMap::new(),
            wants_add: false,
            wants_pick: false,
            deferred: None,
            pending_alt: None,
            demo_deltas: 0,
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
        match config.active_profile().cloned() {
            Some(p) => {
                let password = p
                    .user
                    .as_ref()
                    .and_then(|_| KeyringStore.get(&p.name).ok().flatten());
                shell.connect(p, password, cx);
            }
            // First run (plan E1.6 → E3.1): ask how to reach rtorrent.
            None => shell.show_connection_dialog(window, cx),
        }
    }

    fn toast(&mut self, text: impl Into<SharedString>, error: bool) {
        self.toast = Some((text.into(), Instant::now(), error));
    }

    /// Start (or restart) the engine for `profile`.
    pub fn connect(&mut self, profile: Profile, password: Option<String>, cx: &mut Context<Self>) {
        self.events_task = None;
        self.engine = None;
        let (eng, handle, events) = engine(
            profile.clone(),
            password,
            self.state.polling.engine_config(),
        );
        self.store = handle.store.clone();
        self.table.update(cx, |t, cx| {
            t.phase = Phase::Disconnected;
            t.set_store(handle.store.clone(), cx);
        });
        cx.background_executor().spawn(eng.run()).detach();
        self.events_task = Some(cx.spawn(async move |this, cx| {
            while let Ok(ev) = events.recv().await {
                if this
                    .update(cx, |this, cx| this.on_engine_event(ev, cx))
                    .is_err()
                {
                    break;
                }
            }
        }));
        let local = profile.local_filesystem;
        self.table.update(cx, |t, _| t.local_files = local);
        self.detail.update(cx, |d, _| {
            d.set_store(handle.store.clone());
            d.engine = Some(handle.clone());
            d.local_files = local;
        });
        handle.set_queue(self.state.queue.config());
        self.profile = Some(profile);
        self.engine = Some(handle);
        self.connection = Some(ConnectionState::Connecting);
        cx.notify();
    }

    fn on_engine_event(&mut self, ev: Event, cx: &mut Context<Self>) {
        match ev {
            Event::Connection(c) => {
                if let ConnectionState::Connected(_) = &c {
                    self.alt_reconcile = true;
                    self.notify_after = Some(Instant::now() + Duration::from_secs(10));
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
                self.notify(&d);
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
            }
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
                match dir {
                    Some(d) if std::path::Path::new(&d).exists() => {
                        cx.reveal_path(std::path::Path::new(&d))
                    }
                    Some(d) => self.toast(format!("{d} isn't on this machine"), true),
                    None => {}
                }
            }
            _ => self.toast("Not available yet", false),
        }
    }

    /// Whether the daemon's files are reachable here (enables "Open folder").
    pub fn local_files(&self) -> bool {
        self.profile.as_ref().is_some_and(|p| p.local_filesystem)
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
        let existing = self.profile.clone();
        let dialog =
            cx.new(|cx| ConnectDialog::new(existing, self.config_path.clone(), window, cx));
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
            if let AddEvent::Add(requests) = ev {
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
        let local = self.local_files();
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
        if !self.local_files() {
            if let Some(e) = &self.engine {
                e.send(Action::DeleteRemote(paths), vec![]);
            }
            return;
        }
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

    fn update_tray(&mut self) {
        let state = crate::tray::TrayState {
            down: self.global.down_rate,
            up: self.global.up_rate,
            alt: self.state.alt.on,
            connected: matches!(self.connection, Some(ConnectionState::Connected(_))),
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
            TrayCommand::PauseAll => self.send_all(Action::Pause, cx),
            TrayCommand::ResumeAll => self.send_all(Action::Start, cx),
            TrayCommand::ToggleAlt => {
                let on = !self.state.alt.on;
                self.set_alt(on, cx);
                self.update_tray();
            }
            TrayCommand::Quit => {
                self.save_window(window);
                cx.quit();
            }
        }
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
            .h(px(26.))
            .px(px(6.))
            .flex()
            .items_center()
            .gap(px(4.))
            .rounded(px(4.))
            .when(on, |d| d.bg(p.accent).text_color(p.accent_text))
            .when(!on, move |d| d.hover(move |s| s.bg(hover)))
            .when(connected, |d| {
                d.cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.set_alt(!on, cx)))
            })
            .when(!connected, |d| d.opacity(0.4))
            .tooltip(move |_, cx| cx.new(|_| crate::ui::TooltipView(tip.clone())).into())
            .child(icon("gauge", 16., if on { p.accent_text } else { p.text }))
            .when(on, |d| {
                d.child(div().text_size(px(11.)).child("Alt limits on"))
            })
            .into_any_element()
    }

    fn open_gear_menu(
        &mut self,
        at: gpui::Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let items = vec![
            MenuItem::new("settings", "Settings…").shortcut(keys("secondary-,")),
            MenuItem::new("connection", "Connection…"),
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
                "settings" => this.open_settings(window, cx),
                "connection" => this.show_connection_dialog(window, cx),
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
        let settings = cx.new(|cx| {
            SettingsWindow::new(
                self.state.clone(),
                self.global.clone(),
                connected,
                profile,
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
            SettingsEvent::OpenConnection => {
                self.settings = None;
                self.show_connection_dialog(window, cx);
            }
            SettingsEvent::Edit(f) => {
                let theme = self.state.theme;
                let queue = self.state.queue.clone();
                f(&mut self.state);
                if self.state.queue != queue
                    && let Some(e) = &self.engine
                {
                    e.set_queue(self.state.queue.config());
                }
                if self.state.theme != theme {
                    theme::apply(self.state.theme, window.appearance(), cx);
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
        }
        cx.notify();
    }

    /// Free space where new torrents land (local profiles only, E9.2).
    fn free_space(&self) -> Option<u64> {
        if !self.local_files() || self.global.default_dir.is_empty() {
            return None;
        }
        free_space(std::path::Path::new(&self.global.default_dir))
    }

    /// Desktop notifications for finished and failed torrents (E9.3).
    fn notify(&mut self, d: &blackbird_core::StoreDelta) {
        if self.notify_after.is_none_or(|t| Instant::now() < t) || d.transitions.is_empty() {
            return;
        }
        let (mut done, mut failed) = (Vec::new(), Vec::new());
        {
            let store = self.store.read().unwrap();
            for (id, before, after) in &d.transitions {
                let name = || store.cold(*id).name.to_string();
                let finished = matches!(after, Status::Seeding | Status::Completed)
                    && matches!(before, Status::Downloading | Status::Stalled);
                if finished && self.state.notify_complete {
                    done.push(name());
                } else if *after == Status::Errored
                    && *before != Status::Errored
                    && self.state.notify_errors
                {
                    failed.push(name());
                }
            }
        }
        let summary = |items: &[String], one: &str, many: &str| match items {
            [] => None,
            [n] => Some((one.to_owned(), n.clone())),
            _ => Some((
                format!("{} {many}", items.len()),
                items.iter().take(3).cloned().collect::<Vec<_>>().join("\n"),
            )),
        };
        let notes: Vec<(String, String)> = [
            summary(&done, "Download finished", "downloads finished"),
            summary(&failed, "Torrent error", "torrents have errors"),
        ]
        .into_iter()
        .flatten()
        .collect();
        if notes.is_empty() {
            return;
        }
        // D-Bus calls block; keep them off the UI thread.
        std::thread::spawn(move || {
            for (title, body) in notes {
                if let Err(e) = notify_rust::Notification::new()
                    .appname("Blackbird")
                    .summary(&title)
                    .body(&body)
                    .show()
                {
                    tracing::debug!("notification: {e}");
                }
            }
        });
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

    fn open_theme_menu(
        &mut self,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = self.state.theme;
        let items = ThemeChoice::ALL
            .iter()
            .map(|c| MenuItem::new(format!("{c:?}"), c.label()).checked(*c == current))
            .collect();
        let menu = cx.new(|_| ContextMenu::controlled(items, true).anchor_at(ev.position));
        let sub = cx.subscribe_in(&menu, window, |this, _, ev: &ItemSelected, window, cx| {
            if let Some(choice) = ThemeChoice::ALL.iter().find(|c| format!("{c:?}") == ev.0) {
                this.state.theme = *choice;
                theme::apply(*choice, window.appearance(), cx);
                this.save_state();
            }
            this.menu = None;
            cx.notify();
        });
        self.menu = Some((menu, sub));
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
            Splitter::Details {
                start_y,
                start_height,
            } => {
                self.state.detail_height = (start_height - f32::from(ev.position.y - start_y))
                    .clamp(state::DETAIL_MIN, state::DETAIL_MAX);
            }
        }
        cx.notify();
    }

    // ------------------------------------------------------------------ toolbar

    fn toolbar(&self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let has_sel = !self.table.read(cx).model.selection.is_empty();
        let sep = || div().w(px(1.)).h(px(16.)).mx(px(4.)).bg(p.border);
        let connected = matches!(self.connection, Some(ConnectionState::Connected(_)));
        div()
            .flex()
            .flex_wrap()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .px(px(8.))
            .py(px(6.))
            .min_h(px(28.))
            .border_b_1()
            .border_color(p.border)
            .bg(p.background)
            .child(tab_stop(
                icon_button(
                    "tb-add",
                    "plus",
                    "Add torrent file",
                    format!("Add torrent file  {}", keys("secondary-o")),
                    p.text,
                    p,
                    connected,
                    cx.listener(|this, _, window, cx| this.pick_torrent_files(window, cx)),
                ),
                self.stops.get("tb-add").filter(|_| connected),
                p,
            ))
            .child(tab_stop(
                icon_button(
                    "tb-magnet",
                    "link",
                    "Add magnet link",
                    format!("Add magnet link  {}", keys("secondary-u")),
                    p.text,
                    p,
                    connected,
                    cx.listener(|this, _, window, cx| {
                        this.open_add(Mode::Links, Vec::new(), Vec::new(), window, cx)
                    }),
                ),
                self.stops.get("tb-magnet").filter(|_| connected),
                p,
            ))
            .child(sep())
            .child(tab_stop(
                icon_button(
                    "tb-resume",
                    "play",
                    "Resume selected",
                    format!("Resume  {}", keys("secondary-r")),
                    p.text,
                    p,
                    has_sel && connected,
                    cx.listener(|this, _, _, cx| this.send(Action::Start, cx)),
                ),
                self.stops.get("tb-resume").filter(|_| has_sel && connected),
                p,
            ))
            .child(tab_stop(
                icon_button(
                    "tb-pause",
                    "pause",
                    "Pause selected",
                    format!("Pause  {}", keys("secondary-p")),
                    p.text,
                    p,
                    has_sel && connected,
                    cx.listener(|this, _, _, cx| this.send(Action::Pause, cx)),
                ),
                self.stops.get("tb-pause").filter(|_| has_sel && connected),
                p,
            ))
            .child(tab_stop(
                icon_button(
                    "tb-remove",
                    "trash",
                    "Remove selected",
                    format!(
                        "Remove  {}   ·   with data  {}",
                        keys("delete"),
                        keys("shift-delete")
                    ),
                    p.danger,
                    p,
                    has_sel && connected,
                    cx.listener(|this, _, window, cx| this.request_remove(false, window, cx)),
                ),
                self.stops.get("tb-remove").filter(|_| has_sel && connected),
                p,
            ))
            .child(sep())
            .child(tab_stop(
                icon_button(
                    "tb-up",
                    "arrow-up",
                    "Move up in queue",
                    format!("Move up in queue  {}", keys("secondary-up")),
                    p.text,
                    p,
                    has_sel && connected,
                    cx.listener(|this, _, _, cx| this.send(Action::QueueMove(QueueMove::Up), cx)),
                ),
                self.stops.get("tb-up").filter(|_| has_sel && connected),
                p,
            ))
            .child(tab_stop(
                icon_button(
                    "tb-down",
                    "arrow-down",
                    "Move down in queue",
                    format!("Move down in queue  {}", keys("secondary-down")),
                    p.text,
                    p,
                    has_sel && connected,
                    cx.listener(|this, _, _, cx| this.send(Action::QueueMove(QueueMove::Down), cx)),
                ),
                self.stops.get("tb-down").filter(|_| has_sel && connected),
                p,
            ))
            .child(div().flex_1().min_w(px(24.)))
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
                    .w(px(240.))
                    .child(self.search.clone())
                    .child(div().absolute().left(px(8.)).top(px(7.)).child(icon(
                        "search",
                        14.,
                        p.text_muted,
                    ))),
            )
            .child(
                numerals(div())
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
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, window, cx| this.global_limits(window, cx)))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .ml(px(8.))
                    .text_size(px(12.))
                    .text_color(p.text)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .child(icon("arrow-down", 14., p.success))
                            .child(format::rate(self.global.down_rate)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .child(icon("arrow-up", 14., p.text_muted))
                            .child(format::rate(self.global.up_rate)),
                    ),
            )
            .child(self.alt_button(p, connected, cx))
            .child(tab_stop(
                icon_button(
                    "tb-settings",
                    "settings",
                    "Menu",
                    format!("Settings  {}", keys("secondary-,")),
                    p.text_muted,
                    p,
                    true,
                    // Mouse or Enter/Space: open the menu where the click happened.
                    cx.listener(|this, ev: &gpui::ClickEvent, window, cx| {
                        this.open_gear_menu(ev.position(), window, cx)
                    }),
                ),
                self.stops.get("tb-settings"),
                p,
            ))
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
            "tb-magnet",
            "tb-resume",
            "tb-pause",
            "tb-remove",
            "tb-up",
            "tb-down",
            "search",
            "tb-rates",
            "tb-alt",
            "tb-settings",
            "st-all",
        ] {
            self.ensure_stop(id, cx);
        }
        let facets = self.table.read(cx).model.facets().clone();
        for s in StatusFilter::ALL {
            self.ensure_stop(format!("st-{}", s.label()), cx);
        }
        for (name, _) in &facets.categories {
            self.ensure_stop(format!("cat-{name}"), cx);
        }
        for (group, _) in &facets.trackers {
            self.ensure_stop(format!("tr-{group}"), cx);
        }
        self.ensure_stop("tr-failing", cx);
    }

    fn sidebar(&self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let facets = self.table.read(cx).model.facets().clone();
        let filter = &self.state.filter;
        let hover = p.control_hover;
        let entry = |id: SharedString,
                     text: SharedString,
                     full: SharedString,
                     count: u32,
                     lead: AnyElement,
                     selected: bool| {
            let selector = id.to_string();
            let stop = self.stops.get(&id).cloned();
            let ring = p.focus;
            div()
                .id(id)
                .when_some(stop, move |d, h| {
                    d.track_focus(&h)
                        .focus_visible(move |s| s.border_2().border_color(ring))
                })
                .debug_selector(move || selector.clone())
                .flex()
                .items_center()
                .gap(px(6.))
                .h(px(24.))
                .px(px(6.))
                .rounded(px(4.))
                .text_size(px(12.))
                .cursor_pointer()
                .when(selected, |d| {
                    d.bg(p.accent)
                        .text_color(p.accent_text)
                        .font_weight(FontWeight::MEDIUM)
                })
                .when(!selected, move |d| d.hover(move |s| s.bg(hover)))
                .tooltip(move |_, cx| cx.new(|_| crate::ui::TooltipView(full.clone())).into())
                .child(lead)
                .child(
                    div()
                        .flex_1()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(text),
                )
                .child(
                    numerals(div())
                        .text_size(px(11.))
                        .text_color(if selected {
                            p.accent_text
                        } else {
                            p.text_muted
                        })
                        .child(count.to_string()),
                )
        };
        let heading = |t: &'static str| label(t, p.text_muted).px(px(6.)).pt(px(2.)).pb(px(4.));

        let mut status = div().flex().flex_col().gap(px(1.)).child(heading("Status"));
        status = status.child(
            entry(
                "st-all".into(),
                "All".into(),
                "All torrents".into(),
                facets.all,
                dot(p.text_muted).into_any_element(),
                filter.status.is_none(),
            )
            .on_click(cx.listener(|this, _, _, cx| this.toggle_status(None, cx))),
        );
        for sf in StatusFilter::ALL {
            let n = facets.status.get(&sf).copied().unwrap_or(0);
            if sf == StatusFilter::Checking && n == 0 && filter.status != Some(sf) {
                continue;
            }
            status = status.child(
                entry(
                    format!("st-{sf:?}").into(),
                    sf.label().into(),
                    sf.label().into(),
                    n,
                    dot(status_color(sf.status(), p)).into_any_element(),
                    filter.status == Some(sf),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_status(Some(sf), cx))),
            );
        }

        let mut categories = div()
            .flex()
            .flex_col()
            .gap(px(1.))
            .child(heading("Categories"));
        for (name, n) in facets.categories {
            let text: SharedString = if name.is_empty() {
                "Uncategorized".into()
            } else {
                name.clone().into()
            };
            let selected = filter.category.as_deref() == Some(name.as_str());
            let key = name.clone();
            let (menu_key, drop_key) = (name.clone(), name.clone());
            let accent = p.accent_bright;
            categories = categories.child(
                entry(
                    format!("cat-{name}").into(),
                    text.clone(),
                    text,
                    n,
                    icon("folder", 12., p.text_muted).into_any_element(),
                    selected,
                )
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_category(key.clone(), cx)))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                        this.category_menu(menu_key.clone(), ev, window, cx)
                    }),
                )
                .drag_over::<TorrentDrag>(move |st, _, _, _| st.border_1().border_color(accent))
                .on_drop(cx.listener(move |this, d: &TorrentDrag, _, cx| {
                    this.assign_category(d, drop_key.clone(), cx)
                })),
            );
        }

        let mut trackers = div()
            .flex()
            .flex_col()
            .gap(px(1.))
            .child(heading("Trackers"));
        if facets.failing > 0 {
            let selected = filter.tracker == Some(TrackerFilter::Failing);
            trackers = trackers.child(
                entry(
                    "tr-failing".into(),
                    "All trackers failing".into(),
                    "Every enabled tracker failed its last announce".into(),
                    facets.failing,
                    dot(p.danger).into_any_element(),
                    selected,
                )
                .on_click(
                    cx.listener(|this, _, _, cx| this.toggle_tracker(TrackerFilter::Failing, cx)),
                ),
            );
        }
        for (group, n) in facets.trackers.into_iter().take(100) {
            let text: SharedString = if group.is_empty() {
                "No tracker".into()
            } else {
                group.clone().into()
            };
            let selected = filter.tracker == Some(TrackerFilter::Group(group.clone()));
            let key = group.clone();
            trackers = trackers.child(
                entry(
                    format!("tr-{group}").into(),
                    text.clone(),
                    text,
                    n,
                    icon("globe", 12., p.text_muted).into_any_element(),
                    selected,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle_tracker(TrackerFilter::Group(key.clone()), cx)
                })),
            );
        }
        div()
            .id("sidebar")
            .w(px(self.state.sidebar_width))
            .flex_none()
            .h_full()
            .overflow_y_scroll()
            .p(px(6.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .text_color(p.text)
            .child(status)
            .child(categories)
            .child(trackers)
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
            DetailEvent::TabChanged(tab) => {
                self.state.tab = *tab;
                self.save_state();
            }
            DetailEvent::Toast(text, error) => self.toast(text.clone(), *error),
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

    fn status_bar(&self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let (conn_color, conn_text): (Hsla, SharedString) = match &self.connection {
            Some(ConnectionState::Connected(r)) => (
                p.success,
                format!("Connected · rtorrent {}", r.client_version).into(),
            ),
            Some(ConnectionState::Connecting) => (p.warning, "Connecting…".into()),
            Some(ConnectionState::Reconnecting {
                attempt, retry_in, ..
            }) => (
                p.warning,
                format!(
                    "Reconnecting… (attempt {attempt}, next in {}s)",
                    retry_in.as_secs()
                )
                .into(),
            ),
            None => (p.danger, "Not connected".into()),
        };
        let total = self.store.read().unwrap().len();
        let shown = self.table.read(cx).model.len();
        let cap = |v: u64| {
            if v == 0 {
                "no cap".to_owned()
            } else {
                format!("cap {}", format::rate(v))
            }
        };
        let stale = !matches!(self.connection, Some(ConnectionState::Connected(_)));
        let rate_color = if stale { p.text_dim } else { p.text };
        let theme_name = cx.global::<AppTheme>().name;
        numerals(div())
            .flex_none()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(16.))
            .h(px(24.))
            .px(px(10.))
            .border_t_1()
            .border_color(p.border)
            .bg(p.background)
            .text_color(p.text_muted)
            .text_size(px(11.))
            .overflow_hidden()
            .child(
                div()
                    .id("status-connection")
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_color(conn_color)
                    .cursor_pointer()
                    .on_click(
                        cx.listener(|this, _, window, cx| this.show_connection_dialog(window, cx)),
                    )
                    .child(dot(conn_color))
                    .child(conn_text),
            )
            .child(match self.global.dht_nodes {
                Some(n) => format!("DHT {n} nodes"),
                None => "DHT off".into(),
            })
            .child(if self.global.listen_port > 0 {
                let open = self
                    .incoming_seen
                    .is_some_and(|t| t.elapsed() < Duration::from_secs(30 * 60));
                format!(
                    "Port {} {}",
                    self.global.listen_port,
                    if open {
                        "open"
                    } else {
                        "(reachability unknown)"
                    }
                )
            } else {
                "Port —".into()
            })
            .children(
                self.free_space()
                    .map(|b| format!("Free {}", format::bytes(b))),
            )
            .child(
                match (self.table.read(cx).phase, self.stats.map(|s| s.torrents)) {
                    // E4.6: the count arrives before the rows do.
                    (Phase::Loading, Some(n)) if n > 0 => format!("Loading {n} torrents…"),
                    (Phase::Loading, _) => "Loading torrents…".to_owned(),
                    _ => format!("{shown} of {total} torrents"),
                },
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
            .child(
                div()
                    .id("status-theme")
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, cx.listener(Self::open_theme_menu))
                    .child(format!("Theme: {theme_name}")),
            )
            .child(
                div()
                    .id("status-down")
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, window, cx| this.global_limits(window, cx)))
                    .flex()
                    .gap(px(4.))
                    .text_color(rate_color)
                    .child(format!("↓ {}", format::rate(self.global.down_rate)))
                    .child(
                        div()
                            .text_color(p.text_muted)
                            .child(format!("({})", cap(self.global.down_limit))),
                    ),
            )
            .child(
                div()
                    .id("status-up")
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, window, cx| this.global_limits(window, cx)))
                    .flex()
                    .gap(px(4.))
                    .text_color(rate_color)
                    .child(format!("↑ {}", format::rate(self.global.up_rate)))
                    .child(
                        div()
                            .text_color(p.text_muted)
                            .child(format!("({})", cap(self.global.up_limit))),
                    ),
            )
            .child(format!(
                "Session ↓ {} · ↑ {}",
                format::bytes(self.global.down_total),
                format::bytes(self.global.up_total)
            ))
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
        let mut body = div().flex().flex_1().min_h_0();
        if self.state.sidebar_visible {
            body = body.child(self.sidebar(&p, cx)).child(
                div()
                    .id("split-sidebar")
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
                            this.splitter = Some(Splitter::Sidebar {
                                start_x: ev.position.x,
                                start_width: this.state.sidebar_width,
                            });
                        }),
                    ),
            );
        }
        body = body.child(div().flex_1().min_w_0().h_full().child(self.table.clone()));

        let mut root = div()
            .id("shell")
            .key_context(WINDOW)
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .font_family(SANS)
            .font_features(crate::ui::tabular())
            .text_size(px(12.))
            .bg(p.background)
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
            .on_action(cx.listener(|this, _: &Quit, window, cx| {
                this.save_window(window);
                cx.quit();
            }))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| {
                    if this.splitter.take().is_some() {
                        this.save_state();
                    }
                }),
            )
            .child(self.toolbar(&p, cx))
            .child(body);
        if self.state.detail_visible {
            root = root
                .child(
                    div()
                        .id("split-details")
                        .h(px(4.))
                        .flex_none()
                        .w_full()
                        .border_t_1()
                        .border_color(border)
                        .cursor_row_resize()
                        .hover(move |s| s.bg(accent))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, ev: &MouseDownEvent, _, _| {
                                this.splitter = Some(Splitter::Details {
                                    start_y: ev.position.y,
                                    start_height: this.state.detail_height,
                                });
                            }),
                        ),
                )
                .child(
                    div().flex_none().h(px(self.state.detail_height)).child(
                        // Cached: it repaints only when notified (at most once a second
                        // for engine updates, E7.2), not with every shell render.
                        self.detail
                            .clone()
                            .cached(gpui::StyleRefinement::default().size_full()),
                    ),
                );
        }
        root = root.child(self.status_bar(&p, cx));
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

/// Bytes available to unprivileged users on the filesystem holding `path`.
fn free_space(path: &std::path::Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c` is a valid NUL-terminated path and `st` a properly sized out-parameter.
    let rc = unsafe { libc::statvfs(c.as_ptr(), &mut st) };
    (rc == 0).then(|| st.f_bavail as u64 * st.f_frsize as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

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
