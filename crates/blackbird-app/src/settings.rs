//! Preferences (plan E9.1, frame 2d in E25.4): General, Transfers, Network, Servers,
//! Notifications and Advanced tabs, holding everything v1's Settings sections had. Client settings apply as you type; daemon settings
//! apply a moment after you stop typing, and their failures show next to the field.

use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::time::Duration;

use blackbird_core::Action;
use blackbird_core::engine::{DaemonSettings, GlobalStats};
use gpui::{
    AnyElement, App, ClipboardItem, Context, Entity, EventEmitter, FocusHandle, Focusable,
    FontWeight, IntoElement, ParentElement, Render, SharedString, Styled, Window, div, prelude::*,
    px,
};
use mkit::text_field::{InputChanged, TextField};
use rtorrent_rpc::Value;

use crate::actions::{FocusNext, FocusPrevious, SHORTCUTS, keys};
use crate::limits_dialog::parse_kib;
use crate::prompt::{CONTEXT, Cancel};
use crate::state::{UiState, parse_hhmm};
use crate::theme::{Accent, BackgroundTint, PRESETS, Palette, ThemeChoice, palette};
use crate::ui::{checkbox, icon, mono};

#[path = "settings_activity.rs"]
mod activity_settings;
#[path = "settings_disk_space.rs"]
mod disk_settings;
#[path = "settings_rss.rs"]
mod rss_settings;
#[path = "settings_schedule.rs"]
mod schedule_settings;
#[path = "settings_support.rs"]
mod support_settings;
#[path = "settings_watch.rs"]
mod watch_settings;

/// A saved connection, for the Servers tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerEntry {
    pub name: String,
    pub url: String,
    pub at_launch: bool,
}

/// An edit to the client's settings; the shell applies it to its state and saves.
pub type Edit = Rc<dyn Fn(&mut UiState)>;

pub(crate) enum SettingsEvent {
    Close,
    /// Servers: edit a saved connection, or add one (E25.4).
    EditServer(String),
    AddServer,
    Edit(Edit),
    /// A daemon command for `field` (its result comes back through [`SettingsWindow::done`]).
    Daemon {
        field: &'static str,
        action: Action,
    },
    /// Polling changed: restart the engine with the new intervals.
    RestartEngine,
    CategoryPaths(BTreeMap<String, String>),
    ResetColumns,
    RetryExtraction(String),
    RefreshSupportLog,
    RefreshRSSStatus,
    SaveRSSFeeds(Vec<crate::rss_feed::Feed>),
    PreviewRSS(crate::rss_feed::Feed, u64),
    CheckRSS(String),
    RefreshDiskSpace,
    SaveDiskSpace(String, crate::shell::disk_space::Config),
    ReadActivity(String, crate::shell::activity_view::Query, u64),
    ExportActivity(String, crate::shell::activity_view::Query),
    CheckDiagnostics,
    OpenSupportTorrent(String, blackbird_core::InfoHash),
    TransferSchedule(String, blackbird_core::transfer_schedule::TransferSchedule),
}

/// Frame 2d's tabs (E25.4). v1's sections live inside them: Appearance in General,
/// Downloads and Queue in Transfers, Bandwidth and Daemon in Network, Connection in Servers,
/// Polling and Shortcuts in Advanced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    General,
    Transfers,
    Schedule,
    Network,
    Servers,
    Notifications,
    Advanced,
    SystemLog,
    Diagnostics,
    Activity,
    Rss,
}

impl Section {
    pub const ALL: [Section; 11] = [
        Section::General,
        Section::Transfers,
        Section::Schedule,
        Section::Network,
        Section::Servers,
        Section::Notifications,
        Section::Advanced,
        Section::SystemLog,
        Section::Diagnostics,
        Section::Activity,
        Section::Rss,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Section::General => "General",
            Section::Transfers => "Transfers",
            Section::Schedule => "Schedule",
            Section::Network => "Network",
            Section::Servers => "Servers",
            Section::Notifications => "Notifications",
            Section::Advanced => "Advanced",
            Section::SystemLog => "System Log",
            Section::Diagnostics => "Diagnostics",
            Section::Activity => "Activity",
            Section::Rss => "RSS",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Section::General => "settings",
            Section::Transfers => "transfers",
            Section::Schedule => "clock",
            Section::Network => "globe",
            Section::Servers => "server",
            Section::Notifications => "bell",
            Section::Advanced => "command",
            Section::SystemLog => "file",
            Section::Diagnostics => "info",
            Section::Activity => "transfers",
            Section::Rss => "globe",
        }
    }

    /// A tab by its name, or by the v1 section that now lives in it.
    pub fn named(name: &str) -> Option<Section> {
        let n = name.to_ascii_lowercase();
        Section::ALL
            .into_iter()
            .find(|s| s.label().eq_ignore_ascii_case(&n))
            .or(match n.as_str() {
                "appearance" => Some(Section::General),
                "downloads" | "queue" => Some(Section::Transfers),
                "bandwidth" | "daemon" => Some(Section::Network),
                "connection" => Some(Section::Servers),
                "polling" | "shortcuts" => Some(Section::Advanced),
                _ => None,
            })
    }
}

/// Encryption presets for `protocol.encryption.set` (write-only in rtorrent 0.15).
const ENCRYPTION: &[(&str, &[&str])] = &[
    ("Off", &["none"]),
    ("Allow", &["allow_incoming", "try_outgoing", "enable_retry"]),
    (
        "Prefer plaintext",
        &[
            "allow_incoming",
            "try_outgoing",
            "enable_retry",
            "prefer_plaintext",
        ],
    ),
    (
        "Require",
        &[
            "allow_incoming",
            "try_outgoing",
            "enable_retry",
            "require",
            "require_RC4",
        ],
    ),
];

/// Daemon text fields: (key, label, setter).
const DAEMON_FIELDS: &[(&str, &str, &str)] = &[
    ("port_range", "Listen port range", "network.port_range.set"),
    (
        "max_peers",
        "Max peers per torrent",
        "throttle.max_peers.normal.set",
    ),
    (
        "max_peers_seed",
        "Max peers while seeding (-1: same)",
        "throttle.max_peers.seed.set",
    ),
    (
        "max_uploads",
        "Upload slots per torrent",
        "throttle.max_uploads.set",
    ),
    (
        "max_uploads_global",
        "Upload slots overall (0: no limit)",
        "throttle.max_uploads.global.set",
    ),
    (
        "max_downloads_global",
        "Download slots overall (0: no limit)",
        "throttle.max_downloads.global.set",
    ),
    ("default_dir", "Default save path", "directory.default.set"),
    // rtorrent's seeding ratio group, shown under Queue (docs/spec/automation.md).
    (
        "ratio_min",
        "…once the ratio reaches (%)",
        "group2.seeding.ratio.min.set",
    ),
    (
        "ratio_upload",
        "…and it has uploaded (MiB)",
        "group2.seeding.ratio.upload.set",
    ),
    (
        "ratio_max",
        "Or once the ratio passes (%, 0: none)",
        "group2.seeding.ratio.max.set",
    ),
];

/// Daemon fields shown in the Queue section rather than Daemon.
const RATIO_FIELDS: [&str; 3] = ["ratio_min", "ratio_upload", "ratio_max"];

const POLL_FIELDS: &[(&str, &str)] = &[
    ("active_secs", "Active torrents (0: auto)"),
    ("full_secs", "Full refresh (0: auto)"),
    ("visible_secs", "Visible rows"),
    ("detail_secs", "Detail pane"),
    ("swarm_secs", "Swarm counts"),
    ("static_secs", "Names, paths, trackers"),
    ("busy_percent", "RPC busy budget (%)"),
    ("timeout_secs", "RPC timeout (s)"),
    ("batch", "Max batch size (commands per call)"),
];

/// Validate a daemon field and build its setter's argument.
pub fn daemon_value(key: &str, text: &str) -> Result<Value, String> {
    let t = text.trim();
    match key {
        "port_range" => {
            let (a, b) = t.split_once('-').unwrap_or((t, t));
            match (a.trim().parse::<u16>(), b.trim().parse::<u16>()) {
                (Ok(a), Ok(b)) if a > 0 && a <= b => Ok(Value::from(format!("{a}-{b}"))),
                _ => Err("Use a port or a range like 51413-51420".into()),
            }
        }
        "default_dir" if t.starts_with('/') => Ok(Value::from(t)),
        "default_dir" => Err("Use an absolute path".into()),
        "ratio_upload" => t
            .parse::<i64>()
            .ok()
            .filter(|v| (0..=1 << 30).contains(v))
            .map(|mib| Value::Int(mib << 20))
            .ok_or_else(|| "A whole number of MiB".into()),
        "max_peers_seed" => t
            .parse::<i64>()
            .ok()
            .filter(|v| *v >= -1)
            .map(Value::Int)
            .ok_or_else(|| "A whole number, or -1".into()),
        _ => t
            .parse::<i64>()
            .ok()
            .filter(|v| *v >= 0)
            .map(Value::Int)
            .ok_or_else(|| "A whole number".into()),
    }
}

/// The daemon settings as `.rtorrent.rc` lines (E9.1).
pub fn rc_snippet(d: &DaemonSettings, caps: (u64, u64), encryption: Option<&[&str]>) -> String {
    let yes = |b: bool| if b { "yes" } else { "no" };
    let mut out = vec![
        "# Generated by Blackbird from the running daemon.".to_owned(),
        format!("network.port_range.set = {}", d.port_range),
        format!("network.port_random.set = {}", yes(d.port_random)),
        format!("throttle.max_peers.normal.set = {}", d.max_peers),
        format!("throttle.max_peers.seed.set = {}", d.max_peers_seed),
        format!("throttle.max_uploads.set = {}", d.max_uploads),
        format!("throttle.max_uploads.global.set = {}", d.max_uploads_global),
        format!(
            "throttle.max_downloads.global.set = {}",
            d.max_downloads_global
        ),
        format!("throttle.global_down.max_rate.set_kb = {}", caps.0 / 1024),
        format!("throttle.global_up.max_rate.set_kb = {}", caps.1 / 1024),
        format!("protocol.pex.set = {}", yes(d.pex)),
    ];
    if !d.dht.is_empty() {
        out.push(format!("dht.mode.set = {}", d.dht));
    }
    if !d.default_dir.is_empty() {
        out.push(format!("directory.default.set = {}", d.default_dir));
    }
    out.push(format!("group2.seeding.ratio.min.set = {}", d.ratio_min));
    out.push(format!(
        "group2.seeding.ratio.upload.set = {}",
        d.ratio_upload
    ));
    out.push(format!("group2.seeding.ratio.max.set = {}", d.ratio_max));
    let rule = rtorrent_rpc::move_rule::rc(&d.move_completed);
    if !rule.is_empty() {
        out.push(format!(
            "# Move finished downloads to {} (rtorrent does it).",
            d.move_completed
        ));
        out.push(rule.trim_end().to_owned());
    }
    if d.ratio_enabled {
        out.push("method.insert = rstorrent.ratio.enabled, value, 1".into());
        out.push("group.seeding.ratio.enable =".into());
    }
    match encryption {
        Some(opts) => out.push(format!("protocol.encryption.set = {}", opts.join(","))),
        None => out.push("# protocol.encryption.set: rtorrent can't report it; pick one in Settings to include it".into()),
    }
    out.join("\n") + "\n"
}

pub struct SettingsWindow {
    section: Section,
    /// The saved connections (Servers tab).
    servers: Vec<ServerEntry>,
    state: UiState,
    watch_editor: watch_settings::WatchEditor,
    support: support_settings::Support,
    activity: activity_settings::ActivityEditor,
    disk: disk_settings::Editor,
    rss: rss_settings::Editor,
    schedule_editor: schedule_settings::Editor,
    daemon: Option<DaemonSettings>,
    global: GlobalStats,
    connected: bool,
    profile: String,
    category_paths: BTreeMap<String, String>,
    fields: HashMap<&'static str, Entity<TextField>>,
    categories: Vec<(String, Entity<TextField>)>,
    errors: HashMap<&'static str, String>,
    /// Engine command ids → the field they set.
    pending: HashMap<u64, &'static str>,
    /// Debounce generations per field.
    generation: HashMap<&'static str, u64>,
    encryption: Option<usize>,
    snippet: Option<String>,
    focus: FocusHandle,
    keys: crate::ui::FocusOrder,
    _subs: Vec<gpui::Subscription>,
}

impl EventEmitter<SettingsEvent> for SettingsWindow {}

impl Focusable for SettingsWindow {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn kib(bytes: u64) -> String {
    if bytes == 0 {
        String::new()
    } else {
        (bytes / 1024).to_string()
    }
}

impl SettingsWindow {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        state: UiState,
        global: GlobalStats,
        connected: bool,
        profile: String,
        servers: Vec<ServerEntry>,
        category_paths: BTreeMap<String, String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = SettingsWindow {
            servers,
            section: Section::General,
            daemon: None,
            watch_editor: Default::default(),
            support: Default::default(),
            activity: Default::default(),
            disk: disk_settings::Editor::new(
                state.disk_alerts.get(&profile).cloned().unwrap_or_default(),
            ),
            rss: rss_settings::Editor::from_state(state.rss_feeds.clone(), &profile),
            schedule_editor: schedule_settings::Editor::new(
                state
                    .transfer_schedules
                    .get(&profile)
                    .cloned()
                    .unwrap_or_default(),
            ),
            connected,
            profile,
            fields: HashMap::new(),
            categories: Vec::new(),
            errors: HashMap::new(),
            pending: HashMap::new(),
            generation: HashMap::new(),
            encryption: None,
            snippet: None,
            focus: cx.focus_handle(),
            keys: Default::default(),
            _subs: Vec::new(),
            category_paths: category_paths.clone(),
            global: global.clone(),
            state: state.clone(),
        };
        // Normal caps: the daemon's, or the saved ones while alt limits are on.
        let (down, up) = state
            .alt
            .saved
            .unwrap_or((global.down_limit, global.up_limit));
        let p = &state.polling;
        let initial: Vec<(&'static str, String)> = vec![
            ("down", kib(down)),
            ("up", kib(up)),
            ("alt_down", state.alt.down_kib.to_string()),
            ("alt_up", state.alt.up_kib.to_string()),
            ("from", state.alt.from.clone()),
            ("to", state.alt.to.clone()),
            ("active_secs", p.active_secs.to_string()),
            ("full_secs", p.full_secs.to_string()),
            ("visible_secs", p.visible_secs.to_string()),
            ("detail_secs", p.detail_secs.to_string()),
            ("swarm_secs", p.swarm_secs.to_string()),
            ("static_secs", p.static_secs.to_string()),
            ("busy_percent", p.busy_percent.to_string()),
            ("timeout_secs", p.timeout_secs.to_string()),
            ("batch", p.batch.to_string()),
            ("rpc_log", p.rpc_log.clone()),
            ("q_downloads", state.queue.max_downloads.to_string()),
            ("q_seeds", state.queue.max_seeds.to_string()),
            ("q_slow_kib", state.queue.slow_kib.to_string()),
            ("q_slow_minutes", state.queue.slow_minutes.to_string()),
            ("extract_directory", state.extract.directory.clone()),
            ("extract_labels", state.extract.labels.clone()),
            ("geoip", state.geoip_db.clone()),
        ];
        let timezone = state
            .transfer_schedules
            .get(&this.profile)
            .cloned()
            .unwrap_or_default()
            .timezone;
        for ((key, _), value) in
            schedule_settings::FIELDS
                .into_iter()
                .zip([timezone, "9".into(), "17".into()])
        {
            this.add_field(key, value, cx);
        }
        for ((key, _), value) in schedule_settings::PROFILE_FIELDS
            .into_iter()
            .zip(this.schedule_editor.profile_values())
        {
            this.add_field(key, value, cx);
        }
        for (key, _) in watch_settings::FIELDS {
            this.add_field(key, String::new(), cx);
        }
        for (key, value) in initial {
            this.add_field(key, value, cx);
        }
        for (key, _, _) in DAEMON_FIELDS {
            this.add_field(key, String::new(), cx);
        }
        for key in [
            "rss_name",
            "rss_url",
            "rss_interval",
            "rss_rule_name",
            "rss_include",
            "rss_exclude",
            "rss_destination",
            "rss_label",
            "rss_tags",
        ] {
            this.add_field(key, String::new(), cx);
        }
        this.add_field("support_search", String::new(), cx);
        for (key, value) in this.disk.fields() {
            this.add_field(key, value, cx);
        }
        for key in [
            "activity_search",
            "activity_from",
            "activity_through",
            "activity_group",
            "activity_label",
            "activity_tracker",
        ] {
            this.add_field(key, String::new(), cx);
        }
        this.add_field("move_completed", String::new(), cx);
        let hex = match this.state.accent {
            Accent::Custom(_) => this.state.accent.token(),
            _ => String::new(),
        };
        this.add_field("accent_hex", hex, cx);
        for (cat, path) in category_paths {
            let f = cx.new(|cx| {
                let mut f = TextField::new(cx).with_placeholder("rtorrent's default directory");
                f.set_value(path, cx);
                f
            });
            let name = cat.clone();
            this._subs.push(
                cx.subscribe(&f, move |this: &mut Self, _, ev: &InputChanged, cx| {
                    this.category_paths
                        .insert(name.clone(), ev.0.trim().to_owned());
                    cx.emit(SettingsEvent::CategoryPaths(this.category_paths.clone()));
                }),
            );
            this.categories.push((cat, f));
        }
        this
    }

    fn add_field(&mut self, key: &'static str, value: String, cx: &mut Context<Self>) {
        let f = cx.new(|cx| {
            let mut f = TextField::new(cx).with_placeholder(if matches!(key, "down" | "up") {
                "unlimited"
            } else {
                ""
            });
            f.set_value(value, cx);
            f
        });
        self._subs.push(
            cx.subscribe(&f, move |this: &mut Self, _, ev: &InputChanged, cx| {
                this.changed(key, ev.0.clone(), cx)
            }),
        );
        self.fields.insert(key, f);
    }

    pub fn open_section_named(&mut self, name: &str, cx: &mut Context<Self>) {
        if let Some(s) = Section::named(name) {
            self.open_section(s, cx);
        }
    }

    pub fn open_section(&mut self, section: Section, cx: &mut Context<Self>) {
        self.section = section;
        match section {
            Section::Diagnostics => cx.emit(SettingsEvent::CheckDiagnostics),
            Section::SystemLog => cx.emit(SettingsEvent::RefreshSupportLog),
            Section::Activity => self.refresh_activity(cx),
            Section::Rss => self.open_rss_settings(cx),
            Section::Notifications => cx.emit(SettingsEvent::RefreshDiskSpace),
            _ => {}
        }
        cx.notify();
    }

    /// The daemon's settings arrived (answer to `Action::ReadDaemon`).
    pub fn set_daemon(&mut self, d: DaemonSettings, cx: &mut Context<Self>) {
        let values = [
            ("port_range", d.port_range.clone()),
            ("max_peers", d.max_peers.to_string()),
            ("max_peers_seed", d.max_peers_seed.to_string()),
            ("max_uploads", d.max_uploads.to_string()),
            ("max_uploads_global", d.max_uploads_global.to_string()),
            ("max_downloads_global", d.max_downloads_global.to_string()),
            ("default_dir", d.default_dir.clone()),
            ("ratio_min", d.ratio_min.to_string()),
            ("ratio_upload", (d.ratio_upload >> 20).to_string()),
            ("ratio_max", d.ratio_max.to_string()),
            ("move_completed", d.move_completed.clone()),
        ];
        for (key, v) in values {
            if let Some(f) = self.fields.get(key) {
                f.update(cx, |f, cx| f.set_value(v, cx));
            }
            // Setting the value fires InputChanged; don't send it back to the daemon.
            self.generation
                .entry(key)
                .and_modify(|g| *g += 1)
                .or_insert(1);
            self.errors.remove(key);
        }
        self.daemon = Some(d);
        cx.notify();
    }

    pub fn set_global(&mut self, g: GlobalStats, cx: &mut Context<Self>) {
        self.global = g;
        cx.notify();
    }

    pub fn tracks(&self, id: u64) -> bool {
        self.pending.contains_key(&id)
    }

    pub fn track(&mut self, id: u64, field: &'static str) {
        self.pending.insert(id, field);
    }

    /// An engine command finished; show its failure next to its field.
    pub fn done(&mut self, id: u64, error: Option<String>, cx: &mut Context<Self>) {
        if let Some(field) = self.pending.remove(&id) {
            match error {
                Some(e) => self.errors.insert(field, e),
                None => self.errors.remove(field),
            };
            cx.notify();
        }
    }

    fn edit(&mut self, f: impl Fn(&mut UiState) + 'static, cx: &mut Context<Self>) {
        f(&mut self.state);
        cx.emit(SettingsEvent::Edit(Rc::new(f)));
        cx.notify();
    }

    /// Run `then` 700 ms after the last change to `key`.
    fn debounce(
        &mut self,
        key: &'static str,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
    ) {
        let generation = {
            let g = self.generation.entry(key).or_insert(0);
            *g += 1;
            *g
        };
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(700))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.generation.get(key) == Some(&generation) {
                    then(this, cx);
                }
            });
        })
        .detach();
    }

    fn changed(&mut self, key: &'static str, text: String, cx: &mut Context<Self>) {
        self.errors.remove(key);
        let num = |t: &str| {
            t.trim()
                .parse::<u32>()
                .map_err(|_| "A whole number".to_owned())
        };
        let result: Result<(), String> = (|| {
            match key {
                "disk_percent" | "disk_gib" | "disk_folder" => self.disk.clear_message(),
                "extract_directory" => {
                    let path = text.trim().to_owned();
                    if !path.is_empty()
                        && (!std::path::Path::new(&path).is_absolute()
                            || !std::path::Path::new(&path).is_dir())
                    {
                        return Err("Choose an existing absolute folder".into());
                    }
                    self.edit(move |s| s.extract.directory = path.clone(), cx);
                }
                "extract_labels" => self.edit(move |s| s.extract.labels = text.clone(), cx),
                "accent_hex" => {
                    // Applied once it reads as a colour, as in XXplorer.
                    let t = text.trim();
                    match crate::theme::parse_hex(t) {
                        Some(c) => {
                            let accent = Accent::Custom(c);
                            if self.state.accent != accent {
                                self.edit(move |s| s.accent = accent, cx);
                            }
                        }
                        None if t.trim_start_matches('#').len() >= 6 => {
                            return Err("A colour code like #8e8e93".into());
                        }
                        None => {}
                    }
                }
                "down" | "up" => {
                    let down = parse_kib(self.text("down", cx).as_str())?;
                    let up = parse_kib(self.text("up", cx).as_str())?;
                    let (down, up) = (down * 1024, up * 1024);
                    if self.state.alt.on {
                        // The daemon has the alt caps; these are what turning them off restores.
                        self.edit(move |s| s.alt.saved = Some((down, up)), cx);
                    } else {
                        self.debounce(key, cx, move |_, cx| {
                            cx.emit(SettingsEvent::Daemon {
                                field: "down",
                                action: Action::SetGlobalLimits { down, up },
                            })
                        });
                    }
                }
                "alt_down" => {
                    let v = parse_kib(&text)?;
                    self.edit(move |s| s.alt.down_kib = v, cx);
                }
                "alt_up" => {
                    let v = parse_kib(&text)?;
                    self.edit(move |s| s.alt.up_kib = v, cx);
                }
                "from" | "to" => {
                    parse_hhmm(&text).ok_or("Use HH:MM, 24-hour")?;
                    let t = text.trim().to_owned();
                    if key == "from" {
                        self.edit(move |s| s.alt.from = t.clone(), cx);
                    } else {
                        self.edit(move |s| s.alt.to = t.clone(), cx);
                    }
                }
                "rpc_log" => {
                    let path = text.trim().to_owned();
                    self.edit(move |s| s.polling.rpc_log = path.clone(), cx);
                    self.debounce("polling", cx, |_, cx| cx.emit(SettingsEvent::RestartEngine));
                }
                "support_search" => self.set_support_search(&text, cx),
                key if key.starts_with("rss_") => self.rss_input(key, &text, cx),
                key if key.starts_with("activity_") => self.edit_activity(key, &text, cx),
                key if key.starts_with("weekly_") => self.weekly_text(key, &text, cx),
                key if key.starts_with("watch_") => self.watch_text(key, &text, cx),
                "geoip" => {
                    let path = text.trim().to_owned();
                    if !path.is_empty() {
                        crate::geoip::GeoIp::open(std::path::Path::new(&path))?;
                    }
                    self.edit(move |s| s.geoip_db = path.clone(), cx);
                }
                "q_downloads" | "q_seeds" | "q_slow_kib" | "q_slow_minutes" => {
                    let v = num(&text)?;
                    if key == "q_downloads" && v == 0 {
                        return Err("At least 1".into());
                    }
                    self.edit(
                        move |s| match key {
                            "q_downloads" => s.queue.max_downloads = v,
                            "q_seeds" => s.queue.max_seeds = v,
                            "q_slow_kib" => s.queue.slow_kib = v,
                            _ => s.queue.slow_minutes = v,
                        },
                        cx,
                    );
                }
                "move_completed" => {
                    let template = text.trim().to_owned();
                    rtorrent_rpc::move_rule::split_template(&template)?;
                    self.debounce("move_completed", cx, move |_, cx| {
                        cx.emit(SettingsEvent::Daemon {
                            field: "move_completed",
                            action: Action::SetMoveTemplate(template),
                        });
                        cx.emit(SettingsEvent::Daemon {
                            field: "read",
                            action: Action::ReadDaemon,
                        });
                    });
                }
                k if POLL_FIELDS.iter().any(|(p, _)| *p == k) => {
                    let v = num(&text)?;
                    if !matches!(k, "active_secs" | "full_secs") && v == 0 {
                        return Err("At least 1".into());
                    }
                    self.edit(
                        move |s| {
                            let p = &mut s.polling;
                            match k {
                                "active_secs" => p.active_secs = v,
                                "full_secs" => p.full_secs = v,
                                "visible_secs" => p.visible_secs = v,
                                "detail_secs" => p.detail_secs = v,
                                "swarm_secs" => p.swarm_secs = v,
                                "static_secs" => p.static_secs = v,
                                "timeout_secs" => p.timeout_secs = v,
                                "batch" => p.batch = v,
                                _ => p.busy_percent = v,
                            }
                        },
                        cx,
                    );
                    self.debounce("polling", cx, |_, cx| cx.emit(SettingsEvent::RestartEngine));
                }
                k => {
                    let Some(&(_, _, setter)) = DAEMON_FIELDS.iter().find(|(f, _, _)| *f == k)
                    else {
                        return Ok(());
                    };
                    let value = daemon_value(k, &text)?;
                    let field: &'static str = DAEMON_FIELDS
                        .iter()
                        .find(|(f, _, _)| *f == k)
                        .map(|(f, _, _)| *f)
                        .unwrap_or("daemon");
                    self.debounce(field, cx, move |_, cx| {
                        cx.emit(SettingsEvent::Daemon {
                            field,
                            action: Action::SetDaemon(setter.to_owned(), vec![value]),
                        })
                    });
                }
            }
            Ok(())
        })();
        if let Err(e) = result {
            self.errors.insert(key, e);
        }
        cx.notify();
    }

    fn text(&self, key: &str, cx: &App) -> String {
        self.fields
            .get(key)
            .map(|f| f.read(cx).text().to_owned())
            .unwrap_or_default()
    }

    fn daemon_toggle(
        &mut self,
        field: &'static str,
        setter: &str,
        value: Value,
        cx: &mut Context<Self>,
    ) {
        cx.emit(SettingsEvent::Daemon {
            field,
            action: Action::SetDaemon(setter.to_owned(), vec![value]),
        });
        cx.emit(SettingsEvent::Daemon {
            field: "read",
            action: Action::ReadDaemon,
        });
    }
}

// ----------------------------------------------------------------------------- rendering

fn section_title(text: &'static str) -> gpui::Div {
    div()
        .text_size(px(15.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text)
}

fn hint(text: impl Into<SharedString>, p: &Palette) -> gpui::Div {
    div()
        .text_size(px(12.))
        .text_color(p.text_muted)
        .child(text.into())
}

impl SettingsWindow {
    fn row(&self, label: &'static str, key: &'static str, p: &Palette, cx: &mut App) -> gpui::Div {
        let field = self.fields.get(key).cloned();
        if let Some(f) = &field {
            self.keys.push(f.focus_handle(cx));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .w(px(250.))
                            .flex_none()
                            .text_color(p.text_muted)
                            .child(label),
                    )
                    .child(div().w(px(240.)).children(field)),
            )
            .children(self.errors.get(key).map(|e| {
                div()
                    .pl(px(262.))
                    .text_size(px(12.))
                    .text_color(p.danger)
                    .child(e.clone())
            }))
    }

    fn check(
        &self,
        id: &'static str,
        label: &'static str,
        on: bool,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        self.ring(div().id(id), id, p, cx)
            .debug_selector(move || id.into())
            .flex()
            .gap(px(8.))
            .items_center()
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| this.state_toggle(id, cx)))
            .child(checkbox((id, 0usize), on, p))
            .child(label)
    }

    /// Make `el` a Tab stop in the window's order (E11.3).
    fn ring(
        &self,
        el: gpui::Stateful<gpui::Div>,
        key: impl Into<String>,
        p: &Palette,
        cx: &mut App,
    ) -> gpui::Stateful<gpui::Div> {
        crate::ui::focus_ring(el, &self.keys.handle(key, cx), p)
    }

    /// Checkbox toggles by id.
    fn state_toggle(&mut self, id: &'static str, cx: &mut Context<Self>) {
        let f: fn(&mut UiState) = match id {
            "set-start" => |s| s.start_on_add = !s.start_on_add,
            "set-confirm" => |s| s.confirm_remove = !s.confirm_remove,
            "set-trash" => |s| s.trash_on_delete = !s.trash_on_delete,
            "set-notify-done" => |s| s.notify_complete = !s.notify_complete,
            "set-notify-err" => |s| s.notify_errors = !s.notify_errors,
            "set-notify-trackers" => |s| s.notify_trackers = !s.notify_trackers,
            "set-notify-disk" => |s| s.notify_disk = !s.notify_disk,
            "set-notify-connection" => |s| s.notify_connection = !s.notify_connection,
            "set-notify-sound" => |s| s.notify_sound = !s.notify_sound,
            "set-schedule" => |s| s.alt.schedule = !s.alt.schedule,
            "set-queue" => |s| s.queue.enabled = !s.queue.enabled,
            "set-extract" => |s| {
                s.extract.enabled = !s.extract.enabled;
                if s.extract.enabled {
                    s.extract.since = blackbird_core::log::unix_now();
                }
            },
            "set-extract-label" => |s| s.extract.by_label = !s.extract.by_label,
            "set-extract-torrent" => |s| s.extract.by_torrent = !s.extract.by_torrent,
            "set-faceted" => |s| s.faceted_counts = !s.faceted_counts,
            "set-collapse" => |s| s.collapse_trackers = !s.collapse_trackers,
            "set-remember" => |s| s.remember_filter = !s.remember_filter,
            "set-freeze" => |s| s.freeze_order_on_hover = !s.freeze_order_on_hover,
            "set-compact" => |s| s.compact = !s.compact,
            "set-tray" => |s| s.tray = !s.tray,
            "set-close-tray" => |s| s.close_to_tray = !s.close_to_tray,
            "set-tray-rates" => |s| s.tray_rates = !s.tray_rates,
            "set-trash-torrent" => |s| s.trash_torrent_files = !s.trash_torrent_files,
            _ => return,
        };
        self.edit(f, cx);
    }

    fn downloads(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let s = &self.state;
        let mut cats = div().flex().flex_col().gap(px(6.));
        if self.categories.is_empty() {
            cats = cats.child(hint(
                "No category save paths yet. Right-click a category in the sidebar to set one.",
                p,
            ));
        }
        for (_, f) in &self.categories {
            self.keys.push(f.focus_handle(cx));
        }
        for (name, f) in &self.categories {
            cats = cats.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .w(px(250.))
                            .text_color(p.text_muted)
                            .child(name.clone()),
                    )
                    .child(div().w(px(240.)).child(f.clone())),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(section_title("Downloads"))
            .child(self.row("Default save path (daemon)", "default_dir", p, cx))
            .child(self.row("Move finished downloads to", "move_completed", p, cx))
            .child(hint("rtorrent moves each finished download here itself, even when Blackbird isn't running; {label} becomes the torrent's category, e.g. /downloads/completed/{label}. Empty: downloads stay where they are. The web console edits the same setting.", p))
            .child(self.check(
                "set-start",
                "Start torrents when added",
                s.start_on_add,
                p,
                cx,
            ))
            .child(self.check(
                "set-confirm",
                "Confirm before removing torrents (data deletion always asks)",
                s.confirm_remove,
                p,
                cx,
            ))
            .child(self.check(
                "set-trash",
                "Move deleted data to the trash (local profiles)",
                s.trash_on_delete,
                p,
                cx,
            ))
            .child(self.check(
                "set-trash-torrent",
                "Move .torrent files to the trash after adding them",
                s.trash_torrent_files,
                p,
                cx,
            ))
            .child(
                div()
                    .pt(px(6.))
                    .font_weight(FontWeight::MEDIUM)
                    .child("Category save paths"),
            )
            .child(cats)
            .into_any_element()
    }

    fn bandwidth(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let a = &self.state.alt;
        let mut days = div().flex().gap(px(4.));
        for (i, d) in ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
            .iter()
            .enumerate()
        {
            let on = a.days[i];
            days = days.child(
                self.ring(chip(p, ("set-day", i), *d, on), format!("day-{i}"), p, cx)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.edit(move |s| s.alt.days[i] = !s.alt.days[i], cx)
                    })),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(section_title("Bandwidth"))
            .child(hint(if a.on { "Alternative limits are on: these normal limits come back when they're turned off." } else { "Global limits for the whole daemon. Empty means unlimited." }, p))
            .child(self.row("Download limit (KiB/s)", "down", p, cx))
            .child(self.row("Upload limit (KiB/s)", "up", p, cx))
            .child(div().pt(px(6.)).font_weight(FontWeight::MEDIUM).child("Alternative limits"))
            .child(self.row("Alt download limit (KiB/s)", "alt_down", p, cx))
            .child(self.row("Alt upload limit (KiB/s)", "alt_up", p, cx))
            .child(self.check("set-schedule", "Turn alternative limits on automatically", a.schedule, p, cx))
            .child(div().pl(px(22.)).flex().flex_col().gap(px(6.)).child(days).child(self.row("From (HH:MM)", "from", p, cx)).child(self.row("To (HH:MM)", "to", p, cx)).child(hint("Only while Blackbird is running.", p)))
            .into_any_element()
    }

    fn daemon_section(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let mut col = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(section_title("Daemon"))
            .child(hint("These apply to the running daemon only, not to rtorrent.rc. Use the snippet below to keep them.", p));
        if !self.connected {
            return col
                .child(hint("Connect to a daemon to change its settings.", p))
                .into_any_element();
        }
        let Some(d) = self.daemon.clone() else {
            return col
                .child(hint("Reading the daemon's settings…", p))
                .into_any_element();
        };
        for (key, label, _) in DAEMON_FIELDS
            .iter()
            .filter(|(k, _, _)| *k != "default_dir" && !RATIO_FIELDS.contains(k))
        {
            col = col.child(self.row(label, key, p, cx));
        }
        let random = d.port_random;
        col = col.child(
            self.ring(div().id("set-port-random"), "set-port-random", p, cx)
                .flex()
                .gap(px(8.))
                .items_center()
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.daemon_toggle(
                        "port_random",
                        "network.port_random.set",
                        Value::Int(!random as i64),
                        cx,
                    )
                }))
                .child(checkbox(("set-port-random-box", 0usize), random, p))
                .child("Pick a random port from the range"),
        );
        let pex = d.pex;
        col = col.child(
            self.ring(div().id("set-pex"), "set-pex", p, cx)
                .flex()
                .gap(px(8.))
                .items_center()
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.daemon_toggle("pex", "protocol.pex.set", Value::Int(!pex as i64), cx)
                }))
                .child(checkbox(("set-pex-box", 0usize), pex, p))
                .child("Peer exchange (PeX)"),
        );
        let mut dht = div()
            .flex()
            .gap(px(4.))
            .items_center()
            .child(div().w(px(250.)).text_color(p.text_muted).child("DHT"));
        for mode in ["auto", "on", "off", "disable"] {
            let on = d.dht == mode;
            dht = dht.child(
                self.ring(
                    chip(p, SharedString::from(format!("set-dht-{mode}")), mode, on),
                    format!("dht-{mode}"),
                    p,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.daemon_toggle("dht", "dht.mode.set", Value::from(mode), cx)
                })),
            );
        }
        let mut enc = div().flex().gap(px(4.)).items_center().child(
            div()
                .w(px(250.))
                .text_color(p.text_muted)
                .child("Encryption"),
        );
        for (i, (label, opts)) in ENCRYPTION.iter().enumerate() {
            let on = self.encryption == Some(i);
            enc = enc.child(
                self.ring(
                    chip(p, ("set-enc", i), *label, on),
                    format!("enc-{i}"),
                    p,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.encryption = Some(i);
                    cx.emit(SettingsEvent::Daemon {
                        field: "encryption",
                        action: Action::SetDaemon(
                            "protocol.encryption.set".into(),
                            opts.iter().map(|o| Value::from(*o)).collect(),
                        ),
                    });
                    cx.notify();
                })),
            );
        }
        let caps = (self.global.down_limit, self.global.up_limit);
        let encryption = self.encryption.map(|i| ENCRYPTION[i].1);
        col = col
            .children(["port_random", "pex", "dht", "encryption"].iter().filter_map(|k| self.errors.get(k)).map(|e| div().text_size(px(12.)).text_color(p.danger).child(e.clone())))
            .child(dht)
            .child(enc)
            .child(hint("rtorrent can't report its encryption mode, so none is selected until you pick one.", p))
            .child(
                self.ring(small(p, "set-snippet", "Generate rtorrent.rc snippet"), "set-snippet", p, cx).on_click(cx.listener(move |this, _, _, cx| {
                    let text = rc_snippet(&d, caps, encryption);
                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                    this.snippet = Some(text);
                    cx.notify();
                })),
            );
        if let Some(s) = &self.snippet {
            col = col.child(hint("Copied to the clipboard:", p)).child(
                mono(div())
                    .p(px(8.))
                    .rounded(px(4.))
                    .bg(p.background)
                    .text_size(px(11.))
                    .child(s.clone()),
            );
        }
        col.into_any_element()
    }

    fn queue_section(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let q = &self.state.queue;
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(section_title("Queue"))
            .child(hint("The desktop app or an always-on Blackbird web server can run the queue. Only one client runs it at a time, and both see the same order.", p))
            .child(self.check("set-queue", "Limit how many torrents run at once", q.enabled, p, cx))
            .child(self.row("Active downloads (0: no limit)", "q_downloads", p, cx))
            .child(self.row("Active seeds (0: no limit)", "q_seeds", p, cx))
            .child(self.row("Slow below (KiB/s, 0: off)", "q_slow_kib", p, cx))
            .child(self.row("…for at least (minutes)", "q_slow_minutes", p, cx))
            .child(hint("Slow torrents keep running but don't take a slot. Force start (in the context menu) bypasses the queue.", p))
            .child(self.seeding_ratio(p, cx))
            .into_any_element()
    }

    /// rtorrent's seeding ratio group (E26.2): the daemon applies it, with or without rstorrent.
    fn seeding_ratio(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let col = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .pt(px(8.))
            .child(section_title("Stop seeding at ratio"));
        let Some(d) = self.daemon.as_ref().filter(|_| self.connected) else {
            return col
                .child(hint("Connect to a daemon to change this.", p))
                .into_any_element();
        };
        let on = d.ratio_enabled;
        col.child(
            self.ring(div().id("set-ratio"), "set-ratio", p, cx)
                .flex()
                .gap(px(8.))
                .items_center()
                .cursor_pointer()
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(SettingsEvent::Daemon {
                        field: "ratio",
                        action: Action::SetSeedingRatio(!on),
                    });
                    cx.emit(SettingsEvent::Daemon {
                        field: "read",
                        action: Action::ReadDaemon,
                    });
                }))
                .child(checkbox(("set-ratio-box", 0usize), on, p))
                .child("Stop seeding torrents that reached the ratio"),
        )
        .child(self.row("…once the ratio reaches (%)", "ratio_min", p, cx))
        .child(self.row("…and it has uploaded (MiB)", "ratio_upload", p, cx))
        .child(self.row("Or once the ratio passes (%, 0: none)", "ratio_max", p, cx))
        .child(hint("rtorrent checks every minute, even when Blackbird isn't running, and stops and closes each seeding torrent past the limit. 200% is a ratio of 2.0. A torrent it stopped keeps seeding if you start it again. The web console edits the same settings.", p))
        .into_any_element()
    }

    fn polling(&self, p: &Palette, cx: &mut App) -> AnyElement {
        let mut col = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(section_title("Polling and RPC"))
            .child(hint("Intervals in seconds. Changes reconnect to apply.", p));
        for (key, label) in POLL_FIELDS {
            col = col.child(self.row(label, key, p, cx));
        }
        col.into_any_element()
    }

    fn appearance(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let s = &self.state;
        let mut themes = div().flex().flex_wrap().gap(px(4.));
        for (i, t) in ThemeChoice::ALL.iter().enumerate() {
            let t = *t;
            themes = themes.child(
                self.ring(
                    chip(p, ("set-theme", i), t.label(), s.theme == t),
                    format!("theme-{i}"),
                    p,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| this.edit(move |s| s.theme = t, cx))),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(section_title("Appearance"))
            .child(themes)
            .child(self.tint(p, cx))
            .child(self.accent(p, cx))
            .child(self.row("Peer countries: database file (.mmdb)", "geoip", p, cx))
            .child(hint("DB-IP Lite Country (free, CC BY 4.0) or MaxMind GeoLite2 Country (free account). Blackbird doesn't ship one.", p))
            .child(self.check(
                "set-compact",
                "Compact rows (more torrents on screen)",
                s.compact,
                p,
                cx,
            ))
            .child(self.check(
                "set-faceted",
                "Faceted sidebar counts",
                s.faceted_counts,
                p,
                cx,
            ))
            .child(self.check(
                "set-collapse",
                "Group trackers by domain",
                s.collapse_trackers,
                p,
                cx,
            ))
            .child(self.check(
                "set-remember",
                "Remember the filter between launches",
                s.remember_filter,
                p,
                cx,
            ))
            .child(self.check(
                "set-freeze",
                "Hold row order while hovering the table",
                s.freeze_order_on_hover,
                p,
                cx,
            ))
            .child(
                self.ring(small(p, "set-reset-columns", "Reset columns"), "set-reset-columns", p, cx)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::ResetColumns))),
            )
            .into_any_element()
    }

    /// The dark themes' background, with XXplorer's choices.
    fn tint(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let current = self.state.tint;
        let mut tints = div().flex().flex_wrap().gap(px(4.));
        for (i, tint) in BackgroundTint::ALL.into_iter().enumerate() {
            let key = format!("tint-{i}");
            tints = tints.child(
                self.ring(
                    chip(p, ("set-tint", i), tint.label(), current == tint),
                    key.clone(),
                    p,
                    cx,
                )
                .debug_selector(move || key.clone())
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.state.tint != tint {
                        this.edit(move |s| s.tint = tint, cx);
                    }
                })),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(div().text_color(p.text_muted).child("Background"))
            .child(tints)
            .child(hint(
                "Dark themes only: all but black, with a barely noticeable colour, or the theme's own.",
                p,
            ))
            .into_any_element()
    }

    /// The accent colour, with XXplorer's choices: Plasma's, the theme's, or a swatch or
    /// colour code.
    fn accent(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let current = self.state.accent;
        let mut kinds = div().flex().flex_wrap().gap(px(4.));
        for (i, kind) in Accent::KINDS.into_iter().enumerate() {
            // Plasma's accent is read from kdeglobals; there is nothing to read on macOS.
            if kind == Accent::Plasma && cfg!(target_os = "macos") {
                continue;
            }
            let key = format!("accent-kind-{i}");
            kinds = kinds.child(
                self.ring(
                    chip(p, ("set-accent", i), kind.label(), current.same_kind(kind)),
                    key.clone(),
                    p,
                    cx,
                )
                .debug_selector(move || key.clone())
                .on_click(cx.listener(move |this, _, _, cx| {
                    let accent = match kind {
                        Accent::Custom(_) => crate::theme::parse_hex(&this.text("accent_hex", cx))
                            .map_or(Accent::GRAPHITE, Accent::Custom),
                        other => other,
                    };
                    this.pick_accent(accent, cx);
                })),
            );
        }
        let mut swatches = div().flex().items_center().gap(px(6.));
        for (i, &(name, colour)) in PRESETS.iter().enumerate() {
            let chosen = current == Accent::Custom(colour);
            let [r, g, b] = colour;
            let key = format!("accent-swatch-{i}");
            swatches = swatches.child(
                self.ring(div().id(("accent-swatch", i)), key.clone(), p, cx)
                    .debug_selector(move || key.clone())
                    .role(gpui::Role::RadioButton)
                    .aria_label(name)
                    .aria_selected(chosen)
                    .size(px(20.))
                    .flex_none()
                    .rounded_full()
                    .cursor_pointer()
                    .bg(gpui::rgb(
                        (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b),
                    ))
                    .border_2()
                    .border_color(if chosen { p.text } else { p.background })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.pick_accent(Accent::Custom(colour), cx)
                    })),
            );
        }
        let field = self.fields.get("accent_hex").cloned();
        if let Some(f) = &field {
            self.keys.push(f.focus_handle(cx));
        }
        swatches = swatches.child(
            div()
                .w(px(96.))
                .ml(px(6.))
                .debug_selector(|| "accent-hex".into())
                .children(field),
        );
        let about = match current {
            Accent::Plasma if crate::theme::plasma_accent().is_some() => {
                "Follows the accent colour set in Plasma."
            }
            Accent::Plasma => "No Plasma accent found; using the theme's.",
            Accent::Theme => "The theme's own accent colour.",
            Accent::Custom(_) => {
                "Your own colour, for highlights, focus rings and buttons. Selected rows stay grey in the Blackbird theme."
            }
        };
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(div().text_color(p.text_muted).child("Accent colour"))
            .child(kinds)
            .child(swatches)
            .children(self.errors.get("accent_hex").map(|e| {
                div()
                    .text_size(px(12.))
                    .text_color(p.danger)
                    .child(e.clone())
            }))
            .child(hint(about, p))
            .into_any_element()
    }

    /// Apply an accent, and show a picked colour in the colour-code field.
    fn pick_accent(&mut self, accent: Accent, cx: &mut Context<Self>) {
        if let Accent::Custom(_) = accent
            && let Some(f) = self.fields.get("accent_hex").cloned()
        {
            let token = accent.token();
            f.update(cx, |f, cx| {
                if f.text() != token {
                    f.set_value(token, cx)
                }
            });
        }
        self.errors.remove("accent_hex");
        if self.state.accent != accent {
            self.edit(move |s| s.accent = accent, cx);
        }
        cx.notify();
    }

    /// General: appearance and the tray.
    fn general(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let s = &self.state;
        div()
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(section_title("Tray"))
                    .child(self.check(
                        "set-tray",
                        "Tray icon with Pause all / Resume all and alternative limits",
                        s.tray,
                        p,
                        cx,
                    ))
                    .child(self.check(
                        "set-tray-rates",
                        "Show the rates in the tray",
                        s.tray_rates,
                        p,
                        cx,
                    ))
                    .child(self.check(
                        "set-close-tray",
                        "Keep running in the tray when the window closes",
                        s.close_to_tray,
                        p,
                        cx,
                    ))
                    .child(hint("Linux desktops with a status-notifier tray (KDE, GNOME with the AppIndicator extension).", p)),
            )
            .child(self.appearance(p, cx))
            .into_any_element()
    }

    /// Transfers: where torrents go, adding, the queue and seeding.
    fn transfers(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(self.downloads(p, cx))
            .child(self.queue_section(p, cx))
            .child(self.watch_folders(p, cx))
            .child(self.autoextract(p, cx))
            .into_any_element()
    }

    pub(crate) fn set_extract_jobs(
        &mut self,
        jobs: Vec<crate::shell::extract::ExtractJob>,
        cx: &mut Context<Self>,
    ) {
        self.state.extract_jobs = jobs;
        cx.notify();
    }

    fn autoextract(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let prefs = &self.state.extract;
        let mut panel = div().flex().flex_col().gap(px(7.))
            .child(section_title("AutoExtract"))
            .child(hint("Unpack ZIP and RAR archives after the final move. Original files stay intact for seeding. The desktop app must be running.", p))
            .child(self.row("Output folder", "extract_directory", p, cx))
            .child(self.row("Automatic labels (blank: all)", "extract_labels", p, cx))
            .child(self.check("set-extract", "Extract on completion", prefs.enabled, p, cx))
            .child(self.check("set-extract-label", "Group by label", prefs.by_label, p, cx))
            .child(self.check("set-extract-torrent", "Group by torrent", prefs.by_torrent, p, cx))
            .child(hint("ZIP uses bsdtar and RAR uses unrar on this computer.", p));
        let mut jobs: Vec<_> = self
            .state
            .extract_jobs
            .iter()
            .filter(|j| j.state != "skipped")
            .collect();
        jobs.sort_by_key(|j| std::cmp::Reverse(j.updated));
        for (index, job) in jobs.into_iter().take(30).enumerate() {
            let status = match job.state.as_str() {
                "queued" => "Queued",
                "running" => "Extracting",
                "waiting" => "Waiting for final move",
                "done" => "Extracted",
                "failed" => "Failed",
                _ => "Unknown",
            };
            let mut row = div()
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(hint(format!("{status} · {} · {}", job.name, job.server), p));
            if !job.message.is_empty() {
                row = row.child(hint(&job.message, p));
            }
            for path in &job.outputs {
                row = row.child(hint(path, p));
            }
            if job.state == "failed" {
                let id = job.id.clone();
                row = row.child(
                    small(p, ("extract-retry", index), "Retry extraction").on_click(cx.listener(
                        move |_, _, _, cx| cx.emit(SettingsEvent::RetryExtraction(id.clone())),
                    )),
                );
            }
            panel = panel.child(row);
        }
        panel.into_any_element()
    }

    /// Network: speed limits and the daemon's connection settings.
    fn network(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(self.bandwidth(p, cx))
            .child(self.daemon_section(p, cx))
            .into_any_element()
    }

    /// Servers: the saved connections (E25.1, E25.3).
    fn servers(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let mut list = div().flex().flex_col().gap(px(6.));
        if self.servers.is_empty() {
            list = list.child(hint("No saved connections yet.", p));
        }
        for (i, sv) in self.servers.iter().enumerate() {
            let name = sv.name.clone();
            let current = sv.name == self.profile;
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(12.))
                    .py(px(8.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(p.border)
                    .bg(p.background)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(div().font_weight(FontWeight::MEDIUM).child(format!(
                                "{}{}",
                                sv.name,
                                if current { " · in front" } else { "" }
                            )))
                            .child(
                                mono(div())
                                    .text_size(px(11.))
                                    .text_color(p.text_muted)
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(sv.url.clone()),
                            ),
                    )
                    .when(sv.at_launch, |d| {
                        d.child(
                            div()
                                .text_size(px(11.))
                                .text_color(p.text_muted)
                                .child("connects at launch"),
                        )
                    })
                    .child(
                        self.ring(
                            small(p, ("set-edit-server", i), "Edit…"),
                            format!("edit-server-{i}"),
                            p,
                            cx,
                        )
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(SettingsEvent::EditServer(name.clone()))
                        })),
                    ),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(section_title("Servers"))
            .child(hint(
                if self.connected {
                    "Each saved connection. \"Connect at launch\" ones stay connected beside the one in front; switch between them in the source list."
                } else {
                    "Not connected. Each saved connection; \"Connect at launch\" ones stay connected beside the one in front."
                },
                p,
            ))
            .child(list)
            .child(
                div().flex().child(
                    self.ring(
                        small(p, "set-add-server", "Add a server…"),
                        "set-add-server",
                        p,
                        cx,
                    )
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::AddServer))),
                ),
            )
            .into_any_element()
    }

    /// Notifications (E9.3, E25.6).
    fn notifications(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let s = &self.state;
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(section_title("Notifications"))
            .child(self.check(
                "set-notify-done",
                "When a torrent finishes",
                s.notify_complete,
                p,
                cx,
            ))
            .child(self.check(
                "set-notify-err",
                "When a torrent errors",
                s.notify_errors,
                p,
                cx,
            ))
            .child(self.check(
                "set-notify-trackers",
                "When all of a torrent's trackers stop working",
                s.notify_trackers,
                p,
                cx,
            ))
            .child(self.check(
                "set-notify-connection",
                "When the connection to a server drops",
                s.notify_connection,
                p,
                cx,
            ))
            .child(self.check(
                "set-notify-sound",
                "Play a sound",
                s.notify_sound,
                p,
                cx,
            ))
            .child(hint("Finished downloads say where they ended up (after move on complete), with Show in folder and Copy path where your desktop's notifications have buttons. Servers in the background notify too.", p))
            .child(self.disk_space_section(p, cx))
            .into_any_element()
    }

    /// Advanced: polling, RPC limits and logging, and the shortcuts.
    fn advanced(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(self.polling(p, cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(self.row("RPC log file", "rpc_log", p, cx))
                    .child(hint("Also append the event log (connections, commands, failures) to this file. Empty: off.", p)),
            )
            .child(self.shortcuts(p))
            .into_any_element()
    }

    fn shortcuts(&self, p: &Palette) -> AnyElement {
        let mut col = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(section_title("Shortcuts"))
            .child(hint(
                "Override them in config.toml under [keys], e.g. Resume = \"ctrl-shift-s\".",
                p,
            ));
        for s in SHORTCUTS {
            col = col.child(
                div()
                    .flex()
                    .gap(px(12.))
                    .child(div().w(px(250.)).text_color(p.text_muted).child(s.label))
                    .child(mono(div()).child(keys(s.keys))),
            );
        }
        col.into_any_element()
    }
}

fn small(
    p: &Palette,
    id: impl Into<gpui::ElementId>,
    text: &'static str,
) -> gpui::Stateful<gpui::Div> {
    let hover = p.control_hover;
    let id: gpui::ElementId = id.into();
    let selector = match &id {
        gpui::ElementId::NamedInteger(name, i) => format!("{name}-{i}"),
        other => other.to_string(),
    };
    div()
        .id(id)
        .debug_selector(move || selector.clone())
        .h(px(28.))
        .px(px(12.))
        .flex()
        .flex_none()
        .self_start()
        .items_center()
        .rounded(px(6.))
        .border_1()
        .border_color(p.input_border)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .child(text)
}

fn chip(
    p: &Palette,
    id: impl Into<gpui::ElementId>,
    text: impl Into<SharedString>,
    on: bool,
) -> gpui::Stateful<gpui::Div> {
    let hover = p.control_hover;
    div()
        .id(id)
        .px(px(10.))
        .py(px(3.))
        .rounded_full()
        .border_1()
        .text_size(px(12.))
        .cursor_pointer()
        .border_color(if on { p.accent_bright } else { p.input_border })
        .when(on, |d| d.bg(p.accent).text_color(p.accent_text))
        .when(!on, move |d| d.hover(move |s| s.bg(hover)))
        .child(text.into())
}

impl Render for SettingsWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        self.keys.begin();
        // Frame 2d: a toolbar of tabs, an icon over each label.
        let mut nav = div()
            .flex()
            .justify_center()
            // A narrow window wraps the tabs rather than clipping them.
            .flex_wrap()
            .gap(px(2.))
            .px(px(12.))
            .pb(px(8.));
        for sec in Section::ALL {
            let on = self.section == sec;
            let hover = p.control_hover;
            nav = nav.child(
                self.ring(
                    div().id(SharedString::from(format!("set-nav-{}", sec.label()))),
                    format!("nav-{}", sec.label()),
                    &p,
                    cx,
                )
                .debug_selector(move || format!("set-nav-{}", sec.label()))
                // As wide as its label, which never wraps ("Notifications" outgrew 62 px).
                .flex_none()
                .min_w(px(56.))
                .px(px(5.))
                .whitespace_nowrap()
                .py(px(6.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(4.))
                .rounded(px(7.))
                .cursor_pointer()
                .text_size(px(11.))
                .when(on, |d| d.bg(p.control_hover).text_color(p.text))
                .when(!on, move |d| {
                    d.text_color(p.text_muted).hover(move |st| st.bg(hover))
                })
                .on_click(cx.listener(move |this, _, _, cx| this.open_section(sec, cx)))
                .child(icon(
                    sec.icon(),
                    16.,
                    if on { p.accent_bright } else { p.text_muted },
                ))
                .child(sec.label()),
            );
        }
        let body = match self.section {
            Section::General => self.general(&p, cx),
            Section::Transfers => self.transfers(&p, cx),
            Section::Schedule => self.weekly_schedule(&p, cx),
            Section::Network => self.network(&p, cx),
            Section::Servers => self.servers(&p, cx),
            Section::Notifications => self.notifications(&p, cx),
            Section::Advanced => self.advanced(&p, cx),
            Section::SystemLog => self.system_log(&p, cx),
            Section::Diagnostics => self.diagnostics(&p, cx),
            Section::Activity => self.activity_section(&p, cx),
            Section::Rss => self.rss_section(&p, cx),
        };
        div()
            .id("settings-backdrop")
            .key_context(CONTEXT)
            .on_action(cx.listener(|_, _: &Cancel, _, cx| cx.emit(SettingsEvent::Close)))
            .on_action(
                cx.listener(|this, _: &FocusNext, window, cx| this.keys.cycle(false, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &FocusPrevious, window, cx| {
                    this.keys.cycle(true, window, cx)
                }),
            )
            .track_focus(&self.focus)
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui::hsla(0., 0., 0., 0.45))
            .occlude()
            .child(
                div()
                    .w(px(760.))
                    .h(px(620.))
                    .flex()
                    .flex_col()
                    .rounded(px(10.))
                    .bg(p.hover)
                    .shadow_lg()
                    .border_1()
                    .border_color(p.border)
                    .text_color(p.text)
                    .text_size(px(13.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .border_b_1()
                            .border_color(p.border)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .px(px(16.))
                                    .pt(px(10.))
                                    .pb(px(6.))
                                    .child(div().w(px(60.)))
                                    .child(
                                        div()
                                            .flex_1()
                                            .flex()
                                            .justify_center()
                                            .text_size(px(13.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(self.section.label()),
                                    )
                                    .child(
                                        div().w(px(60.)).flex().justify_end().child(
                                            self.ring(
                                                small(&p, "set-close", "Done"),
                                                "set-close",
                                                &p,
                                                cx,
                                            )
                                            .on_click(
                                                cx.listener(|_, _, _, cx| {
                                                    cx.emit(SettingsEvent::Close)
                                                }),
                                            ),
                                        ),
                                    ),
                            )
                            .child(nav),
                    )
                    .child(
                        div()
                            .id("settings-body")
                            .debug_selector(|| "settings-body".into())
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .px(px(28.))
                            .py(px(20.))
                            .child(body),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_daemon_values() {
        assert_eq!(
            daemon_value("port_range", "51413"),
            Ok(Value::from("51413-51413"))
        );
        assert_eq!(
            daemon_value("port_range", " 6881 - 6889 "),
            Ok(Value::from("6881-6889"))
        );
        assert!(
            daemon_value("port_range", "abc").is_err(),
            "rtorrent itself would accept this"
        );
        assert!(daemon_value("port_range", "9-1").is_err());
        assert_eq!(daemon_value("max_peers", "150"), Ok(Value::Int(150)));
        assert!(daemon_value("max_peers", "-1").is_err());
        assert_eq!(daemon_value("max_peers_seed", "-1"), Ok(Value::Int(-1)));
        assert!(daemon_value("default_dir", "relative").is_err());
        assert_eq!(daemon_value("ratio_upload", "20"), Ok(Value::Int(20 << 20)));
        assert!(daemon_value("ratio_upload", "-1").is_err());
        assert!(rtorrent_rpc::move_rule::split_template("downloads/{label}").is_err());
        assert_eq!(daemon_value("ratio_min", "150"), Ok(Value::Int(150)));
    }

    #[test]
    fn snippet_lines() {
        let d = DaemonSettings {
            port_range: "51413-51413".into(),
            max_peers: 200,
            max_peers_seed: -1,
            dht: "disable".into(),
            default_dir: "/downloads".into(),
            ratio_min: 200,
            ratio_upload: 20 << 20,
            ..Default::default()
        };
        let s = rc_snippet(&d, (1024 * 1024, 0), Some(ENCRYPTION[1].1));
        assert!(s.contains("network.port_range.set = 51413-51413\n"));
        assert!(s.contains("throttle.global_down.max_rate.set_kb = 1024\n"));
        assert!(s.contains("dht.mode.set = disable\n"));
        assert!(s.contains("protocol.encryption.set = allow_incoming,try_outgoing,enable_retry\n"));
        assert!(rc_snippet(&d, (0, 0), None).contains("# protocol.encryption.set"));
        assert!(s.contains("group2.seeding.ratio.upload.set = 20971520\n"));
        assert!(!s.contains("group.seeding.ratio.enable"));
        assert!(!s.contains("rstorrent.move."));
        let moving = DaemonSettings {
            move_completed: "/downloads/completed/{label}".into(),
            ..d.clone()
        };
        assert!(
            rc_snippet(&moving, (0, 0), None)
                .contains(&rtorrent_rpc::move_rule::rc("/downloads/completed/{label}"))
        );
        let on = DaemonSettings {
            ratio_enabled: true,
            ..d
        };
        assert!(rc_snippet(&on, (0, 0), None).contains(
            "method.insert = rstorrent.ratio.enabled, value, 1\ngroup.seeding.ratio.enable =\n"
        ));
    }
}
