//! UI state persisted between runs in `state.toml` (plan E3.1, E4.4): window geometry,
//! pane sizes, theme, column layout, sort and the open detail tab.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::table::columns::{ColumnId, ColumnLayout};
use crate::table::filter::Filter;
use crate::theme::{Accent, BackgroundTint, ThemeChoice};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WindowState {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub maximized: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tab {
    #[default]
    General,
    Peers,
    Files,
    Trackers,
    Log,
}

impl Tab {
    /// In frame 2a's order, with Log kept as a fifth tab.
    pub const ALL: [Tab; 5] = [
        Tab::General,
        Tab::Files,
        Tab::Peers,
        Tab::Trackers,
        Tab::Log,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Tab::General => "General",
            Tab::Peers => "Peers",
            Tab::Files => "Files",
            Tab::Trackers => "Trackers",
            Tab::Log => "Log",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SortState {
    pub column: ColumnId,
    pub descending: bool,
}

impl Default for SortState {
    fn default() -> Self {
        SortState {
            column: ColumnId::Name,
            descending: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiState {
    pub window: Option<WindowState>,
    pub sidebar_width: f32,
    /// The inspector's width (E24.5).
    pub inspector_width: f32,
    pub sidebar_visible: bool,
    pub detail_visible: bool,
    pub theme: ThemeChoice,
    /// The accent colour (Settings › General › Appearance), as in XXplorer.
    pub accent: Accent,
    /// The dark themes' background tint, as in XXplorer.
    pub tint: BackgroundTint,
    pub columns: ColumnLayout,
    pub sort: SortState,
    pub tab: Tab,
    /// Keep row order still while the pointer is over the table (E4.2).
    pub freeze_order_on_hover: bool,
    /// Sidebar selection and search, restored on launch when `remember_filter` (E5.6).
    pub filter: Filter,
    pub remember_filter: bool,
    /// Faceted sidebar counts (E5.4); can be turned off for very large libraries.
    pub faceted_counts: bool,
    /// Group trackers by registrable domain (E5.3).
    pub collapse_trackers: bool,
    /// The source list's Trackers section is expanded (E24.2).
    pub trackers_open: bool,
    /// Ask before removing torrents (data is always confirmed), E6.5.
    pub confirm_remove: bool,
    /// Remove-with-data moves local files to the trash instead of deleting them.
    pub trash_on_delete: bool,
    /// Save paths used in the Add dialog, most recent first (E6.1).
    pub recent_paths: Vec<String>,
    /// "Start immediately" in the Add dialog starts checked.
    pub start_on_add: bool,
    /// Desktop notifications (E9.3).
    pub notify_complete: bool,
    pub notify_errors: bool,
    /// Notify when all of a torrent's trackers start failing (E25.6).
    pub notify_trackers: bool,
    /// Enable low disk space warnings. The per-profile thresholds live below.
    pub notify_disk: bool,
    pub disk_alerts: std::collections::BTreeMap<String, crate::shell::disk_space::Config>,
    /// Notify when a server's connection drops (E25.6).
    pub notify_connection: bool,
    /// Play the notification sound (E25.6).
    pub notify_sound: bool,
    pub alt: AltLimits,
    pub polling: Polling,
    pub queue: QueuePrefs,
    pub extract: crate::shell::extract::ExtractPrefs,
    pub transfer_schedules:
        std::collections::BTreeMap<String, blackbird_core::transfer_schedule::TransferSchedule>,
    pub weekly_normal: std::collections::BTreeMap<String, (u64, u64)>,
    pub extract_jobs: Vec<crate::shell::extract::ExtractJob>,
    /// Compact table rows (22 px instead of 26).
    pub compact: bool,
    /// Show a tray icon with rates and quick actions (E9.3).
    pub tray: bool,
    /// Closing the window keeps the app running in the tray (E25.4).
    pub close_to_tray: bool,
    /// The tray's tooltip shows the rates (E25.4).
    pub tray_rates: bool,
    /// Move a local `.torrent` file to the trash once it has been added (E25.4).
    pub trash_torrent_files: bool,
    /// Legacy single watch folder, moved to watch_folders on first connection.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub watch_folder: String,
    pub rss_feeds: Vec<crate::rss_feed::Feed>,
    pub watch_folders: Vec<crate::shell::autotools::WatchFolder>,
    pub watch_history: Vec<crate::shell::autotools::WatchImport>,
    /// A MaxMind-format country database for peer flags (E7.3); empty for none.
    pub geoip_db: String,
}

/// The client-managed queue (E10). Off by default: turning it on can stop running
/// downloads beyond the limit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct QueuePrefs {
    pub enabled: bool,
    pub max_downloads: u32,
    /// 0: unlimited.
    pub max_seeds: u32,
    /// Don't count torrents below this KiB/s for `slow_minutes` (0: count all).
    pub slow_kib: u32,
    pub slow_minutes: u32,
}

impl Default for QueuePrefs {
    fn default() -> Self {
        let d = blackbird_core::queue::QueueConfig::default();
        QueuePrefs {
            enabled: false,
            max_downloads: d.max_downloads,
            max_seeds: d.max_seeds,
            slow_kib: d.slow_kib,
            slow_minutes: d.slow_minutes,
        }
    }
}

impl QueuePrefs {
    pub fn config(&self) -> Option<blackbird_core::queue::QueueConfig> {
        self.enabled.then_some(blackbird_core::queue::QueueConfig {
            max_downloads: self.max_downloads,
            max_seeds: self.max_seeds,
            slow_kib: self.slow_kib,
            slow_minutes: self.slow_minutes,
        })
    }
}

/// Alternative speed limits (E8.2). `saved` holds the daemon's normal caps while the alt
/// caps are on, so they can be restored exactly, even after a restart.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AltLimits {
    pub on: bool,
    pub down_kib: u64,
    pub up_kib: u64,
    /// Normal global caps in bytes/s, captured when alt limits turned on.
    pub saved: Option<(u64, u64)>,
    /// Turn on automatically during `from`–`to` on the checked days (while the app runs).
    pub schedule: bool,
    /// Monday first.
    pub days: [bool; 7],
    /// "HH:MM", local time. `to` before `from` wraps past midnight.
    pub from: String,
    pub to: String,
}

impl Default for AltLimits {
    fn default() -> Self {
        AltLimits {
            on: false,
            down_kib: 1024,
            up_kib: 256,
            saved: None,
            schedule: false,
            days: [true, true, true, true, true, false, false],
            from: "09:00".into(),
            to: "17:00".into(),
        }
    }
}

/// "HH:MM" → minutes since midnight.
pub fn parse_hhmm(s: &str) -> Option<u32> {
    let (h, m) = s.trim().split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

impl AltLimits {
    /// Whether the schedule says alt limits should be on at `weekday` (0 = Monday) and
    /// `minute` past midnight. A range past midnight belongs to the day it starts on.
    pub fn scheduled(&self, weekday: usize, minute: u32) -> bool {
        let (Some(from), Some(to)) = (parse_hhmm(&self.from), parse_hhmm(&self.to)) else {
            return false;
        };
        let day = |d: usize| self.days[d % 7];
        if from <= to {
            day(weekday) && (from..to).contains(&minute)
        } else {
            (day(weekday) && minute >= from) || (day(weekday + 6) && minute < to)
        }
    }
}

/// Polling intervals (E9.1 Polling), in seconds; 0 means "pick by torrent count".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Polling {
    pub active_secs: u32,
    pub full_secs: u32,
    pub visible_secs: u32,
    pub detail_secs: u32,
    pub swarm_secs: u32,
    pub static_secs: u32,
    /// Share of wall time RPC may take before polling backs off, in percent.
    pub busy_percent: u32,
    /// How long one RPC may take (E25.4).
    pub timeout_secs: u32,
    /// Commands per multicall (E25.4).
    pub batch: u32,
    /// Append the event log to this file; empty: off (E25.4).
    pub rpc_log: String,
}

impl Default for Polling {
    fn default() -> Self {
        let d = blackbird_core::EngineConfig::default();
        Polling {
            active_secs: 0,
            full_secs: 0,
            visible_secs: d.visible_interval.as_secs() as u32,
            detail_secs: d.detail_interval.as_secs() as u32,
            swarm_secs: d.swarm_interval.as_secs() as u32,
            static_secs: d.static_interval.as_secs() as u32,
            busy_percent: (d.busy_budget * 100.0).round() as u32,
            timeout_secs: d.timeout.as_secs() as u32,
            batch: d.batch as u32,
            rpc_log: String::new(),
        }
    }
}

impl Polling {
    pub fn engine_config(&self) -> blackbird_core::EngineConfig {
        use std::time::Duration;
        let secs = |s: u32| Duration::from_secs(s.max(1) as u64);
        let auto = |s: u32| (s > 0).then(|| Duration::from_secs(s as u64));
        blackbird_core::EngineConfig {
            active_interval: auto(self.active_secs),
            full_interval: auto(self.full_secs),
            visible_interval: secs(self.visible_secs),
            detail_interval: secs(self.detail_secs),
            swarm_interval: secs(self.swarm_secs),
            static_interval: secs(self.static_secs),
            busy_budget: (self.busy_percent.clamp(1, 50) as f64) / 100.0,
            timeout: secs(self.timeout_secs.clamp(1, 600)),
            batch: (self.batch as usize).clamp(1, 10_000),
            log_file: (!self.rpc_log.trim().is_empty()).then(|| self.rpc_log.trim().into()),
            ..Default::default()
        }
    }
}

impl UiState {
    /// Remember a save path (most recent first, at most 8).
    pub fn remember_path(&mut self, path: &str) {
        let path = path.trim().trim_end_matches('/').to_owned();
        if path.is_empty() {
            return;
        }
        self.recent_paths.retain(|p| *p != path);
        self.recent_paths.insert(0, path);
        self.recent_paths.truncate(8);
    }
}

impl Default for UiState {
    fn default() -> Self {
        UiState {
            window: None,
            sidebar_width: SIDEBAR_DEFAULT,
            inspector_width: INSPECTOR_DEFAULT,
            sidebar_visible: true,
            detail_visible: true,
            theme: ThemeChoice::default(),
            accent: Accent::default(),
            tint: BackgroundTint::default(),
            columns: ColumnLayout::default(),
            sort: SortState::default(),
            tab: Tab::default(),
            freeze_order_on_hover: true,
            filter: Filter::default(),
            remember_filter: true,
            faceted_counts: true,
            collapse_trackers: true,
            trackers_open: false,
            confirm_remove: true,
            trash_on_delete: true,
            recent_paths: Vec::new(),
            start_on_add: true,
            notify_complete: true,
            notify_errors: true,
            notify_trackers: true,
            notify_disk: true,
            disk_alerts: Default::default(),
            notify_connection: true,
            notify_sound: false,
            alt: AltLimits::default(),
            polling: Polling::default(),
            queue: QueuePrefs::default(),
            extract: Default::default(),
            transfer_schedules: Default::default(),
            weekly_normal: Default::default(),
            extract_jobs: Vec::new(),
            compact: false,
            tray: true,
            close_to_tray: false,
            tray_rates: true,
            trash_torrent_files: false,
            watch_folder: String::new(),
            rss_feeds: Vec::new(),
            watch_folders: Vec::new(),
            watch_history: Vec::new(),
            geoip_db: String::new(),
        }
    }
}

/// XXplorer's Dark sidebar: 240 wide at its 85 % scale (see `source_list`).
pub const SIDEBAR_DEFAULT: f32 = 204.0;
pub const SIDEBAR_MIN: f32 = 140.0;
pub const SIDEBAR_MAX: f32 = 360.0;
pub const INSPECTOR_DEFAULT: f32 = 340.0;
pub const INSPECTOR_MIN: f32 = 280.0;
pub const INSPECTOR_MAX: f32 = 640.0;

impl UiState {
    /// `$XDG_STATE_HOME/blackbird/desktop/state.toml`.
    pub fn default_path() -> PathBuf {
        dirs::state_dir()
            .or_else(dirs::config_dir)
            .unwrap_or_else(|| PathBuf::from("."))
            .join(blackbird_core::legacy::NAME)
            .join("desktop")
            .join("state.toml")
    }

    /// Read state; anything missing or unreadable falls back to defaults.
    pub fn load(path: &Path) -> Self {
        let mut s: UiState = std::fs::read_to_string(path)
            .ok()
            .and_then(|t| {
                toml::from_str(&t)
                    .map_err(|e| tracing::warn!("ignoring {}: {e}", path.display()))
                    .ok()
            })
            .unwrap_or_default();
        s.sidebar_width = s.sidebar_width.clamp(SIDEBAR_MIN, SIDEBAR_MAX);
        s.inspector_width = s.inspector_width.clamp(INSPECTOR_MIN, INSPECTOR_MAX);
        s.columns.repair();
        s
    }

    /// Write atomically (temp file + rename).
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = toml::to_string_pretty(self).expect("state serializes");
        // Feed URLs may contain private tracker passkeys.
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let tmp = path.with_extension(format!("toml.{}.tmp", std::process::id()));
        let result = (|| {
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .truncate(true)
                .write(true)
                .mode(0o600)
                .open(&tmp)?;
            std::fs::set_permissions(&tmp, std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
            file.write_all(text.as_bytes())?;
            std::fs::rename(&tmp, path)
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(tmp);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alt_schedule() {
        let mut a = AltLimits::default();
        // Weekdays 09:00–17:00.
        assert!(a.scheduled(0, 9 * 60));
        assert!(!a.scheduled(0, 17 * 60), "end is exclusive");
        assert!(!a.scheduled(5, 10 * 60), "Saturday is off");
        // Overnight 22:00–06:00 on Fridays only: Friday night and Saturday morning.
        a.from = "22:00".into();
        a.to = "06:00".into();
        a.days = [false, false, false, false, true, false, false];
        assert!(a.scheduled(4, 23 * 60));
        assert!(a.scheduled(5, 5 * 60));
        assert!(
            !a.scheduled(4, 5 * 60),
            "Friday morning belongs to Thursday night"
        );
        a.from = "25:00".into();
        assert!(!a.scheduled(4, 23 * 60), "bad times never match");
    }

    #[test]
    fn polling_maps_to_engine_config() {
        let p = Polling {
            active_secs: 0,
            full_secs: 30,
            busy_percent: 90,
            ..Default::default()
        };
        let c = p.engine_config();
        assert_eq!(
            (c.active_interval, c.full_interval),
            (None, Some(std::time::Duration::from_secs(30)))
        );
        assert_eq!(c.busy_budget, 0.5, "clamped");
    }

    #[test]
    fn remembers_recent_paths() {
        let mut s = UiState::default();
        for p in ["/a", "/b/", "/a", " ", "/c"] {
            s.remember_path(p);
        }
        assert_eq!(s.recent_paths, vec!["/c", "/a", "/b"]);
        for i in 0..20 {
            s.remember_path(&format!("/p{i}"));
        }
        assert_eq!(s.recent_paths.len(), 8);
    }

    #[test]
    fn round_trip_and_clamping() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.toml");
        assert_eq!(UiState::load(&path), UiState::default());
        let mut s = UiState {
            sidebar_width: 9999.0,
            theme: ThemeChoice::Light,
            accent: crate::theme::Accent::Custom([0xe5, 0x48, 0x4d]),
            tint: BackgroundTint::Teal,
            ..Default::default()
        };
        s.window = Some(WindowState {
            x: 10.0,
            y: 20.0,
            width: 1300.0,
            height: 800.0,
            maximized: true,
        });
        s.sort = SortState {
            column: ColumnId::Down,
            descending: true,
        };
        s.save(&path).unwrap();
        let back = UiState::load(&path);
        assert_eq!(back.sidebar_width, SIDEBAR_MAX);
        assert_eq!(
            (back.theme, back.sort, back.window),
            (ThemeChoice::Light, s.sort, s.window)
        );
        std::fs::write(&path, "not = [valid").unwrap();
        assert_eq!(UiState::load(&path), UiState::default());
    }
}
