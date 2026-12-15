//! Desktop-only disk checks. Daemon paths are translated through the active
//! server profile, then sampled off the UI thread.
use std::collections::HashMap;
use std::os::unix::{ffi::OsStrExt, fs::MetadataExt};
use std::path::{Component, Path};

use blackbird_core::profile::LocalPaths;
use serde::{Deserialize, Serialize};

use super::*;

const GIB: u64 = 1 << 30;
const MAX_PATHS: usize = 64;
const MAX_FOLDERS: usize = 24;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct Config {
    pub automatic: bool,
    pub minimum_percent: u32,
    pub minimum_gib: u32,
    pub folders: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            automatic: true,
            minimum_percent: 10,
            minimum_gib: 0,
            folders: vec![],
        }
    }
}

impl Config {
    pub(crate) fn validated(mut self) -> Result<Self, String> {
        if self.minimum_percent > 99 || self.minimum_gib > 1_000_000 {
            return Err("Use 0–99 percent and 0–1,000,000 GiB.".into());
        }
        if self.minimum_percent == 0 && self.minimum_gib == 0 {
            return Err("Set at least one free space threshold.".into());
        }
        if self.folders.len() > MAX_FOLDERS {
            return Err(format!("Monitor up to {MAX_FOLDERS} additional folders."));
        }
        let mut folders = Vec::new();
        for item in self.folders {
            let folder = normalize(&item).ok_or(
                "Enter an absolute rTorrent folder path without control characters or ‘..’.",
            )?;
            if !folders.contains(&folder) {
                folders.push(folder);
            }
        }
        self.folders = folders;
        Ok(self)
    }
}

fn normalize(value: &str) -> Option<String> {
    let value = value.trim();
    let path = Path::new(value);
    (value.len() <= 4096
        && !value.chars().any(char::is_control)
        && path.is_absolute()
        && !path.components().any(|part| part == Component::ParentDir))
    .then(|| {
        path.components()
            .collect::<PathBuf>()
            .to_string_lossy()
            .into_owned()
    })
}

#[derive(Clone, Default)]
pub(crate) struct View {
    pub checked: Option<i64>,
    pub volumes: Vec<Volume>,
}

#[derive(Clone, Debug)]
pub(crate) struct Volume {
    pub paths: Vec<String>,
    pub free: Option<u64>,
    pub total: Option<u64>,
    pub low: bool,
    device: Option<u64>,
}

impl Volume {
    pub(crate) fn amount(&self) -> String {
        match (self.free, self.total) {
            (Some(free), Some(total)) => format!(
                "{:.2} GiB free ({:.1}%)",
                free as f64 / GIB as f64,
                100. * free as f64 / total as f64
            ),
            _ => "Space could not be checked".into(),
        }
    }

    fn note(&self) -> String {
        format!("{} · {}", self.paths[0], self.amount())
    }
}

#[derive(Default)]
pub(super) struct Runtime {
    next: u64,
    servers: HashMap<String, Check>,
}

#[derive(Default)]
struct Check {
    attempted: Option<Instant>,
    job: Option<u64>,
    view: View,
    low: HashMap<u64, Vec<String>>,
    meter: Option<(String, u64, u64)>,
}

impl Runtime {
    pub(super) fn meter(&self, server: &str, directory: &str) -> Option<(u64, u64)> {
        let (path, free, total) = self.servers.get(server)?.meter.as_ref()?;
        (normalize(directory).as_ref() == Some(path)).then_some((*free, *total))
    }
    pub(super) fn reset(&mut self, server: &str) {
        self.servers.remove(server);
    }
    pub(super) fn reset_all(&mut self) {
        self.servers.clear();
    }

    fn refresh_config(&mut self, server: &str, reset_latch: bool) {
        if let Some(check) = self.servers.get_mut(server) {
            check.attempted = None;
            check.job = None;
            check.view = View::default();
            if reset_latch {
                check.low.clear();
            }
        }
    }

    pub(super) fn warning(&self, server: &str) -> Option<String> {
        let low: Vec<_> = self
            .servers
            .get(server)?
            .view
            .volumes
            .iter()
            .filter(|v| v.low)
            .collect();
        (!low.is_empty()).then(|| low.iter().map(|v| v.note()).collect::<Vec<_>>().join("\n"))
    }
}

#[allow(clippy::unnecessary_cast)] // statvfs field widths differ between Linux and macOS
fn check_path(paths: &LocalPaths, remote: &str) -> Option<(u64, u64, u64)> {
    let path = paths.to_local(remote)?.canonicalize().ok()?;
    if !paths.same_machine {
        let mount = paths
            .map
            .iter()
            .filter(|map| Path::new(remote).starts_with(&map.remote))
            .max_by_key(|map| map.remote.trim_end_matches('/').len())?;
        if !path.starts_with(Path::new(&mount.local).canonicalize().ok()?) {
            return None;
        }
    }
    let meta = path.metadata().ok()?;
    if !meta.is_dir() {
        return None;
    }
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut st = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: CString lives through the call, and statvfs initializes st on success.
    if unsafe { libc::statvfs(c.as_ptr(), st.as_mut_ptr()) } != 0 {
        return None;
    }
    let st = unsafe { st.assume_init() };
    let block = st.f_frsize as u64;
    let total = (st.f_blocks as u64).saturating_mul(block);
    (total > 0).then(|| {
        (
            meta.dev(),
            total,
            (st.f_bavail as u64).saturating_mul(block),
        )
    })
}

fn sample(paths: Vec<String>, filesystem: impl Fn(&str) -> Option<(u64, u64, u64)>) -> Vec<Volume> {
    let mut devices = HashMap::new();
    let mut volumes: Vec<Volume> = vec![];
    for path in paths {
        let Some((device, total, free)) = filesystem(&path) else {
            volumes.push(Volume {
                paths: vec![path],
                free: None,
                total: None,
                low: false,
                device: None,
            });
            continue;
        };
        if let Some(&i) = devices.get(&device) {
            let volume: &mut Volume = &mut volumes[i];
            volume.paths.push(path);
            if Some(free) < volume.free {
                volume.free = Some(free);
                volume.total = Some(total);
            }
        } else {
            devices.insert(device, volumes.len());
            volumes.push(Volume {
                paths: vec![path],
                free: Some(free),
                total: Some(total),
                low: false,
                device: Some(device),
            });
        }
    }
    volumes
}

fn is_low(config: &Config, total: u64, free: u64, was_low: bool) -> bool {
    let (mut percent, mut bytes) = (
        f64::from(config.minimum_percent),
        u64::from(config.minimum_gib) * GIB,
    );
    if was_low {
        if percent > 0. {
            percent = (percent + 2.).min(100.);
        }
        if bytes > 0 {
            bytes += (bytes / 10).min(GIB);
        }
    }
    (bytes > 0 && free < bytes) || (percent > 0. && 100. * free as f64 / (total as f64) < percent)
}

impl Check {
    fn apply(&mut self, config: &Config, mut volumes: Vec<Volume>) -> (Vec<Volume>, Vec<Volume>) {
        let mut warned = Vec::new();
        let mut recovered = Vec::new();
        let mut present = HashMap::new();
        for v in &mut volumes {
            let (Some(device), Some(total), Some(free)) = (v.device, v.total, v.free) else {
                continue;
            };
            present.insert(device, ());
            let was_low = self.low.contains_key(&device);
            v.low = is_low(config, total, free, was_low);
            if v.low {
                if !was_low {
                    warned.push(v.clone());
                }
                self.low.insert(device, v.paths.clone());
            } else if was_low {
                recovered.push(v.clone());
                self.low.remove(&device);
            }
        }
        // Temporarily inaccessible locations do not re-arm warnings.
        self.low.retain(|id, paths| {
            present.contains_key(id)
                || volumes
                    .iter()
                    .any(|v| v.device.is_none() && paths.contains(&v.paths[0]))
        });
        self.view = View {
            checked: Some(blackbird_core::log::unix_now()),
            volumes,
        };
        (warned, recovered)
    }
}

impl Shell {
    pub(super) fn publish_disk_space(&self, cx: &mut Context<Self>) {
        if let Some((window, _)) = &self.settings {
            window.update(cx, |w, cx| {
                w.set_disk_space_status(
                    |server| {
                        self.disk_space
                            .servers
                            .get(server)
                            .map(|c| c.view.clone())
                            .unwrap_or_default()
                    },
                    cx,
                )
            });
        }
    }

    pub(super) fn save_disk_space(
        &mut self,
        server: &str,
        config: disk_space::Config,
        cx: &mut Context<Self>,
    ) {
        let name = server.to_owned();
        let old = self.state.disk_alerts.insert(name.clone(), config.clone());
        let result = self.state.save(&self.state_path);
        if result.is_err() {
            if let Some(old) = old {
                self.state.disk_alerts.insert(name.clone(), old);
            } else {
                self.state.disk_alerts.remove(&name);
            }
        } else {
            let before = old.unwrap_or_default();
            if before != config {
                self.disk_space.refresh_config(
                    server,
                    before.minimum_gib != config.minimum_gib
                        || before.minimum_percent != config.minimum_percent,
                );
            }
        }
        if let Some((window, _)) = &self.settings {
            window.update(cx, |w, cx| {
                w.disk_space_saved(
                    &name,
                    result.map(|()| config).map_err(|e| e.to_string()),
                    cx,
                )
            });
        }
        self.publish_disk_space(cx);
        self.tick_disk_space(server, cx);
    }

    pub(super) fn tick_disk_space(&mut self, server: &str, cx: &mut Context<Self>) {
        if self.disk_space.servers.get(server).is_some_and(|c| {
            c.job.is_some()
                || c.attempted
                    .is_some_and(|t| t.elapsed() < Duration::from_secs(60))
        }) {
            return;
        }

        let (profile, global, store) =
            if let Some(profile) = self.profile.as_ref().filter(|p| p.name == server) {
                if !matches!(self.connection, Some(ConnectionState::Connected(_))) {
                    return;
                }
                (profile, &self.global, &self.store)
            } else if let Some(other) = self
                .others
                .iter()
                .find(|s| s.profile.name == server && s.connected())
            {
                (&other.profile, &other.global, &other.store)
            } else {
                return;
            };
        let config = self
            .state
            .disk_alerts
            .get(server)
            .cloned()
            .unwrap_or_default();
        let config = config.validated().unwrap_or_default();
        let paths = profile.local_paths();
        let enabled = self.state.notify_disk;
        let mut candidates = if enabled {
            config.folders.clone()
        } else {
            Vec::new()
        };
        if enabled && config.automatic {
            let mut add = |value: &str| {
                if candidates.len() < MAX_PATHS
                    && let Some(path) = normalize(value)
                    && !candidates.contains(&path)
                {
                    candidates.push(path);
                }
                candidates.len() == MAX_PATHS
            };
            add(&global.default_dir);
            for root in profile
                .download_roots
                .iter()
                .chain(profile.path_map.iter().map(|m| &m.remote))
            {
                add(root);
            }
            if paths.any() {
                let store = store.read().unwrap();
                for row in store.ids() {
                    if store.hot(row).has(flag::COMPLETE) {
                        continue;
                    }
                    let directory = storage_dir(store.hot(row), store.cold(row));
                    if paths.to_local(&directory).is_some() && add(&directory) {
                        break;
                    }
                }
            }
        }
        // Avoid replacing a proper sample on every polling tick while the daemon
        // is still sending its initial inventory and default directory.
        if candidates.is_empty() && config.automatic && global.default_dir.is_empty() {
            return;
        }
        let default = normalize(&global.default_dir);
        self.disk_space.next += 1;
        let token = self.disk_space.next;
        let check = self.disk_space.servers.entry(server.into()).or_default();
        check.job = Some(token);
        check.attempted = Some(Instant::now());
        let name = server.to_owned();
        let task = cx.background_spawn(async move {
            let volumes = sample(candidates, |path| check_path(&paths, path));
            let meter = default.and_then(|path| {
                let (free, total) =
                    if let Some(volume) = volumes.iter().find(|v| v.paths.contains(&path)) {
                        (volume.free?, volume.total?)
                    } else {
                        let (_, total, free) = check_path(&paths, &path)?;
                        (free, total)
                    };
                Some((path, free, total))
            });
            (volumes, meter)
        });
        cx.spawn(async move |this, cx| {
            let (volumes, meter) = task.await;
            let _ = this.update(cx, |this, cx| {
                this.finish_disk_space(&name, token, &config, volumes, meter, cx)
            });
        })
        .detach();
    }

    fn finish_disk_space(
        &mut self,
        server: &str,
        token: u64,
        config: &Config,
        volumes: Vec<Volume>,
        meter: Option<(String, u64, u64)>,
        cx: &mut Context<Self>,
    ) {
        let Some(check) = self
            .disk_space
            .servers
            .get_mut(server)
            .filter(|c| c.job == Some(token))
        else {
            return;
        };
        check.job = None;
        check.meter = meter;
        if !self.state.notify_disk {
            cx.notify();
            return;
        }
        let (warnings, recovered) = check.apply(config, volumes);
        if let Some(first) = warnings.first() {
            let more = if warnings.len() > 1 {
                format!(" · {} more", warnings.len() - 1)
            } else {
                String::new()
            };
            self.toast(
                format!("Low disk space · {server} · {}{more}", first.note()),
                true,
            );
        }
        self.deliver(
            warnings
                .iter()
                .map(|v| crate::notify::Note {
                    title: format!("Low disk space · {server}"),
                    body: v.note(),
                    location: None,
                })
                .collect(),
        );
        for (title, level, volumes) in [
            ("Low disk space", "warn", warnings),
            ("Disk space recovered", "info", recovered),
        ] {
            for volume in volumes {
                let message = format!("{title} · {}", volume.note());
                self.support_journal.append(support_view::Entry::new(
                    "Blackbird",
                    level,
                    server,
                    title,
                    &message,
                ));
            }
        }
        self.publish_disk_space(cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use blackbird_core::profile::PathMap;

    #[test]
    fn each_filesystem_warns_once_and_rearms_after_recovery() {
        let config = Config {
            minimum_gib: 5,
            ..Config::default()
        };
        let mut check = Check::default();
        let paths = vec![
            "/downloads/a".into(),
            "/downloads/b".into(),
            "/other".into(),
        ];
        let read = |free, unavailable| {
            sample(paths.clone(), |path| match path {
                "/other" => Some((2, 100 * GIB, 40 * GIB)),
                _ if unavailable => None,
                _ => Some((1, 100 * GIB, free * GIB)),
            })
        };
        let (warned, recovered) = check.apply(&config, read(9, false));
        assert_eq!(warned.len(), 1);
        assert_eq!(warned[0].paths, ["/downloads/a", "/downloads/b"]);
        assert!(recovered.is_empty());
        assert!(check.apply(&config, read(9, false)).0.is_empty());
        let (warned, recovered) = check.apply(&config, read(0, true));
        assert!(warned.is_empty() && recovered.is_empty());
        assert!(check.view.volumes[0].free.is_none());
        let (warned, recovered) = check.apply(&config, read(11, false));
        assert!(warned.is_empty() && recovered.is_empty());
        assert!(check.view.volumes[0].low);
        assert_eq!(check.apply(&config, read(12, false)).1.len(), 1);
        assert_eq!(check.apply(&config, read(8, false)).0.len(), 1);
        assert!(is_low(&config, 20 * GIB, 4 * GIB, false));
        assert!(is_low(&config, 20 * GIB, 5 * GIB, true));
        assert!(!is_low(&config, 20 * GIB, 6 * GIB, true));
    }

    #[test]
    fn maps_locations_checks_real_storage_and_refuses_an_outside_link() {
        let local = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let first = local.path().join("a");
        let second = local.path().join("b");
        std::fs::create_dir(first).unwrap();
        std::fs::create_dir(second).unwrap();
        std::os::unix::fs::symlink(outside.path(), local.path().join("out")).unwrap();
        let paths = LocalPaths {
            same_machine: false,
            map: vec![PathMap {
                remote: "/downloads".into(),
                local: local.path().to_string_lossy().into_owned(),
            }],
        };
        let volumes = sample(
            vec![
                "/downloads/a".into(),
                "/downloads/b".into(),
                "/downloads/out".into(),
            ],
            |path| check_path(&paths, path),
        );
        assert_eq!(volumes.len(), 2);
        assert_eq!(volumes[0].paths.len(), 2);
        assert!(volumes[0].total.unwrap() > 0);
        assert!(volumes[1].free.is_none());
        assert!(check_path(&paths, "/unmapped").is_none());
    }

    #[test]
    fn profile_configuration_round_trips_with_legacy_default() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("state.toml");
        let config = Config {
            automatic: false,
            minimum_percent: 0,
            minimum_gib: 20,
            folders: vec!["/downloads/video/".into(), "/downloads/video".into()],
        }
        .validated()
        .unwrap();
        assert_eq!(config.folders, ["/downloads/video"]);
        let mut state = UiState::default();
        assert!(state.notify_disk);
        assert_eq!(Config::default().minimum_percent, 10);
        state.disk_alerts.insert("seedbox".into(), config.clone());
        state.save(&file).unwrap();
        assert_eq!(UiState::load(&file).disk_alerts["seedbox"], config);
    }
}
