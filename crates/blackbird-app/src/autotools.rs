//! Desktop Watch Folders and AutoTools. The desktop reads local descriptors, while the
//! selected rTorrent owns the downloads, queue and completion moves.
use std::collections::{HashMap, HashSet};
use std::fs::{self, Metadata, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use blackbird_core::engine::ConnectionState;
use blackbird_core::torrent::{Magnet, TorrentInfo};
use blackbird_core::{Action, AddRequest, AddSource, EngineHandle, Event, InfoHash};
use gpui::{AppContext, Context};
use rtorrent_rpc::cmd::LoadOption;
use serde::{Deserialize, Serialize};

use super::Shell;

const EVERY: Duration = Duration::from_secs(10);
const SETTLE: Duration = Duration::from_secs(2);
const ACK_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_DESCRIPTOR: u64 = 10 << 20;
const MAX_HISTORY: usize = 200;
pub const MAX_RULES: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WatchFolder {
    pub server: String,
    pub path: String,
    pub destination: String,
    pub completed: String,
    pub label: String,
    pub tags: String,
    pub recursive: bool,
    pub mirror: bool,
    pub auto_label: bool,
    pub start: bool,
    // Desktop uses the operating system's trash in place of permanent deletion.
    pub trash: bool,
}

impl Default for WatchFolder {
    fn default() -> Self {
        Self {
            server: String::new(),
            path: String::new(),
            destination: String::new(),
            completed: String::new(),
            label: String::new(),
            tags: String::new(),
            recursive: false,
            mirror: false,
            auto_label: false,
            start: true,
            trash: false,
        }
    }
}

fn normal_absolute(path: &Path) -> bool {
    path.is_absolute()
        && path
            .components()
            .all(|c| matches!(c, Component::RootDir | Component::Normal(_)))
}

impl WatchFolder {
    pub fn normalize(mut self) -> Result<Self, String> {
        let root = Path::new(self.path.trim());
        if !normal_absolute(root) {
            return Err("Enter an absolute local watch folder".into());
        }
        let root = root
            .canonicalize()
            .map_err(|e| format!("Watch folder: {e}"))?;
        if !root.is_dir() || root.components().any(|c| c.as_os_str() == ".added") {
            return Err("Choose a local directory outside .added".into());
        }
        self.path = root
            .to_str()
            .ok_or("Watch folder must be valid UTF-8")?
            .into();
        for dir in [&mut self.destination, &mut self.completed] {
            *dir = dir.trim().to_owned();
            if !dir.is_empty()
                && (!normal_absolute(Path::new(dir)) || dir.chars().any(char::is_control))
            {
                return Err("Destinations must be absolute directories as seen by rTorrent".into());
            }
        }
        if !self.recursive && (self.mirror || self.auto_label) {
            return Err("Enable recursive watching to mirror paths or use folder labels".into());
        }
        self.label = self.label.trim().to_owned();
        if self.label.chars().any(char::is_control) {
            return Err("Labels cannot contain control characters".into());
        }
        let mut tags: Vec<_> = self
            .tags
            .split(',')
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .collect();
        tags.sort_by_cached_key(|t| (t.to_lowercase(), *t));
        tags.dedup();
        if tags.len() > 32
            || tags
                .iter()
                .any(|t| t.chars().count() > 64 || t.chars().any(char::is_control))
        {
            return Err(
                "Use up to 32 tags, each at most 64 characters with no control characters".into(),
            );
        }
        self.tags = tags.join(",");
        Ok(self)
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct WatchRoute {
    pub destination: String,
    pub completed: String,
    pub label: String,
}

pub fn route(folder: &WatchFolder, relative: &str, default: &str) -> Result<WatchRoute, String> {
    let rel = Path::new(relative);
    if relative.chars().any(char::is_control)
        || descriptor(rel).is_none()
        || relative
            .split('/')
            .any(|c| c.is_empty() || c.starts_with('.'))
        || rel.components().any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err("Enter a relative .torrent or .magnet path without hidden folders".into());
    }
    let parent = rel.parent().unwrap_or(Path::new(""));
    if !folder.recursive && !parent.as_os_str().is_empty() {
        return Err("Enable recursive watching for subfolders".into());
    }
    let place = |base: &str| {
        if folder.mirror && !base.is_empty() && !parent.as_os_str().is_empty() {
            Path::new(base).join(parent).to_string_lossy().into_owned()
        } else {
            base.to_owned()
        }
    };
    let base = if folder.destination.is_empty() {
        default
    } else {
        &folder.destination
    };
    if (folder.mirror || !folder.completed.is_empty()) && !normal_absolute(Path::new(base)) {
        return Err("Set a download destination or wait for rTorrent to report its default".into());
    }
    let destination = place(base);
    let completed = place(&folder.completed);
    let completed = if Path::new(&completed) == Path::new(&destination) {
        String::new()
    } else {
        completed
    };
    let label = if folder.label.is_empty() && folder.auto_label {
        parent.to_string_lossy().into_owned()
    } else {
        folder.label.clone()
    };
    Ok(WatchRoute {
        destination,
        completed,
        label,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchImport {
    pub server: String,
    pub folder: String,
    pub file: String,
    pub status: String,
    pub message: String,
    pub at: i64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hash: String,
}

impl WatchImport {
    fn new(folder: &WatchFolder, file: &str, status: &str, message: impl Into<String>) -> Self {
        Self {
            server: folder.server.clone(),
            folder: folder.path.clone(),
            file: file.into(),
            status: status.into(),
            message: message.into(),
            at: blackbird_core::log::unix_now(),
            hash: String::new(),
        }
    }
}

struct DropFile {
    folder: WatchFolder,
    relative: String,
    metadata: Metadata,
    hash: InfoHash,
    request: AddRequest,
    route: WatchRoute,
}

impl DropFile {
    fn path(&self) -> PathBuf {
        Path::new(&self.folder.path).join(&self.relative)
    }
    fn report(&self, status: &str, message: impl Into<String>) -> WatchImport {
        let mut item = WatchImport::new(&self.folder, &self.relative, status, message);
        item.hash = self.hash.to_string();
        item
    }
}

struct Pending {
    file: DropFile,
    sent: Instant,
    acknowledged: bool,
    duplicate: bool,
}

#[derive(Default)]
pub(super) struct WatchRuntime {
    checked: HashMap<String, Instant>,
    scanning: HashSet<String>,
    pending: HashMap<(String, u64), Pending>,
    finishing: HashSet<PathBuf>,
}

impl WatchRuntime {
    pub(super) fn reset(&mut self, server: &str) {
        self.checked.remove(server);
        self.pending.retain(|(name, _), _| name != server);
    }
}

impl Shell {
    pub(super) fn migrate_watch(&mut self, server: &str) {
        if self.state.watch_folder.is_empty() {
            return;
        }
        // Preserve the previous folder and its options, even if it is presently offline.
        let path = std::mem::take(&mut self.state.watch_folder);
        let path = fs::canonicalize(&path)
            .ok()
            .and_then(|p| p.into_os_string().into_string().ok())
            .unwrap_or(path);
        self.state.watch_folders.push(WatchFolder {
            server: server.into(),
            path,
            start: self.state.start_on_add,
            trash: self.state.trash_torrent_files,
            ..WatchFolder::default()
        });
        self.save_state();
    }

    fn watch_engine(&self, server: &str) -> Option<(&EngineHandle, &str)> {
        if self.profile.as_ref().is_some_and(|p| p.name == server) {
            return matches!(self.connection, Some(ConnectionState::Connected(_)))
                .then(|| (self.engine.as_ref(), self.global.default_dir.as_str()))
                .and_then(|(e, dir)| Some((e?, dir)));
        }
        let other = self
            .others
            .iter()
            .find(|p| p.profile.name == server && p.connected())?;
        Some((&other.engine, &other.global.default_dir))
    }

    pub(super) fn watch_event(
        &mut self,
        server: &str,
        event: &Event,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Event::CommandDone { id, error } = event
            && let Some(pending) = self.autotools.pending.get_mut(&(server.into(), *id))
        {
            if error.as_deref().is_none_or(|e| e == "Already added") {
                pending.acknowledged = true;
                pending.duplicate = error.is_some();
                self.confirm_watch(server, cx);
            } else if let Some(pending) = self.autotools.pending.remove(&(server.into(), *id)) {
                self.save_watch_history(
                    [pending
                        .file
                        .report("failed", error.as_deref().unwrap_or_default())],
                    cx,
                );
            }
            return true; // background and foreground failures go to import history
        }
        if matches!(event, Event::Stats(_) | Event::Delta(_)) {
            self.confirm_watch(server, cx);
        }
        if !matches!(event, Event::Stats(_)) {
            return false;
        }
        if self.profile.as_ref().is_some_and(|p| p.name == server) {
            self.migrate_watch(server);
        }
        if self.autotools.scanning.contains(server)
            || self
                .autotools
                .checked
                .get(server)
                .is_some_and(|t| t.elapsed() < EVERY)
        {
            return false;
        }
        let Some((_, default)) = self.watch_engine(server) else {
            return false;
        };
        let default = default.to_owned();
        let rules = self.state.watch_folders.clone();
        if !rules.iter().any(|r| r.server == server) {
            return false;
        }
        let server = server.to_owned();
        self.autotools
            .checked
            .insert(server.clone(), Instant::now());
        self.autotools.scanning.insert(server.clone());
        let name = server.clone();
        let task =
            cx.background_spawn(async move { scan(&rules, &name, &default, SystemTime::now()) });
        cx.spawn(async move |this, cx| {
            let (files, history) = task.await;
            let _ = this.update(cx, |this, cx| {
                this.autotools.scanning.remove(&server);
                let Some((handle, _)) = this.watch_engine(&server) else {
                    return;
                };
                let handle = handle.clone();
                let history: Vec<_> = history
                    .into_iter()
                    .filter(|item| {
                        this.state
                            .watch_folders
                            .iter()
                            .any(|r| r.server == item.server && r.path == item.folder)
                    })
                    .collect();
                this.save_watch_history(history, cx);
                for file in files {
                    if !this.state.watch_folders.contains(&file.folder)
                        || this.autotools.finishing.contains(&file.path())
                        || this.autotools.pending.iter().any(|((name, _), p)| {
                            p.file.path() == file.path()
                                || (name == &server && p.file.hash == file.hash)
                        })
                    {
                        continue;
                    }
                    let id = handle.send(Action::Add(file.request.clone()), vec![]);
                    this.autotools.pending.insert(
                        (server.clone(), id),
                        Pending {
                            file,
                            sent: Instant::now(),
                            acknowledged: false,
                            duplicate: false,
                        },
                    );
                }
            });
        })
        .detach();
        false
    }

    fn confirm_watch(&mut self, server: &str, cx: &mut Context<Self>) {
        let Some((handle, _)) = self.watch_engine(server) else {
            return;
        };
        let inventory = handle.store.clone();
        let store = inventory.read().unwrap();
        let mut confirmed = Vec::new();
        let mut failed = Vec::new();
        self.autotools.pending.retain(|key @ (name, _), pending| {
            if name != server {
                return true;
            }
            if pending.acknowledged && store.id(&pending.file.hash).is_some() {
                confirmed.push(key.clone());
            } else if pending.sent.elapsed() >= ACK_TIMEOUT {
                failed.push(pending.file.report(
                    "failed",
                    "rTorrent did not confirm the torrent. The source was kept for retry.",
                ));
                return false;
            }
            true
        });
        drop(store);
        for key in confirmed {
            let pending = self.autotools.pending.remove(&key).unwrap();
            let path = pending.file.path();
            let duplicate = pending.duplicate;
            self.autotools.finishing.insert(path.clone());
            let task = cx.background_spawn(async move {
                let file = pending.file;
                match finish(&file) {
                    Ok(()) if duplicate => {
                        file.report("duplicate", "The torrent is already in rTorrent.")
                    }
                    Ok(()) => file.report("added", placement_summary(&file.route)),
                    Err(e) => file.report(
                        "failed",
                        format!("Torrent is in rTorrent, but the source was kept: {e}"),
                    ),
                }
            });
            cx.spawn(async move |this, cx| {
                let item = task.await;
                let _ = this.update(cx, |this, cx| {
                    this.autotools.finishing.remove(&path);
                    this.save_watch_history([item], cx);
                });
            })
            .detach();
        }
        self.save_watch_history(failed, cx);
    }

    fn save_watch_history(
        &mut self,
        results: impl IntoIterator<Item = WatchImport>,
        cx: &mut Context<Self>,
    ) {
        let history = &mut self.state.watch_history;
        let mut changed = false;
        for item in results {
            if let Some(i) = history.iter().position(|p| {
                p.server == item.server
                    && p.folder == item.folder
                    && p.file == item.file
                    && p.status == item.status
            }) {
                if history[i].message == item.message
                    && matches!(item.status.as_str(), "failed" | "skipped")
                {
                    continue;
                }
                history.remove(i);
            }
            let level = match item.status.as_str() {
                "failed" => "error",
                "skipped" => "warn",
                _ => "info",
            };
            let mut record = super::support_view::Entry::new(
                "Automation",
                level,
                &item.server,
                "Watch folder import",
                &format!(
                    "Watch folder · {} · {} — {}",
                    item.status, item.file, item.message
                ),
            );
            if !item.hash.is_empty() {
                record.hash = Some(item.hash.clone());
            }
            self.support_journal.append(record);
            history.insert(0, item);
            changed = true;
        }
        if !changed {
            return;
        }
        history.truncate(MAX_HISTORY);
        if let Some((window, _)) = &self.settings {
            let history = history.clone();
            window.update(cx, |w, cx| w.set_watch_history(history, cx));
        }
        self.save_state();
    }
}

pub fn placement_summary(route: &WatchRoute) -> String {
    let initial = if route.destination.is_empty() {
        "rTorrent default"
    } else {
        &route.destination
    };
    let label = if route.label.is_empty() {
        "no label"
    } else {
        &route.label
    };
    if route.completed.is_empty() {
        format!("Download to {initial} · Label {label}")
    } else {
        format!(
            "Download to {initial} · Move to {} when complete · Label {label}",
            route.completed
        )
    }
}

fn descriptor(path: &Path) -> Option<bool> {
    let ext = path.extension()?.to_str()?;
    if ext.eq_ignore_ascii_case("torrent") {
        Some(true)
    } else if ext.eq_ignore_ascii_case("magnet") {
        Some(false)
    } else {
        None
    }
}

fn scan(
    rules: &[WatchFolder],
    server: &str,
    default: &str,
    now: SystemTime,
) -> (Vec<DropFile>, Vec<WatchImport>) {
    let roots: HashSet<_> = rules.iter().map(|f| Path::new(&f.path)).collect();
    let mut files = Vec::new();
    let mut history = Vec::new();
    for folder in rules.iter().filter(|f| f.server == server) {
        let root = Path::new(&folder.path);
        // Do not follow a watch root that has been replaced with a symlink.
        if !normal_absolute(root) || root.canonicalize().as_deref().ok() != Some(root) {
            history.push(WatchImport::new(
                folder,
                "",
                "failed",
                "The local watch folder is unavailable or has moved.",
            ));
            continue;
        }
        let mut dirs = vec![root.to_owned()];
        while let Some(dir) = dirs.pop() {
            let entries = match fs::read_dir(&dir) {
                Ok(entries) => entries,
                Err(e) => {
                    history.push(WatchImport::new(
                        folder,
                        &dir.strip_prefix(root).unwrap_or(&dir).to_string_lossy(),
                        "failed",
                        format!("Cannot read watch directory: {e}"),
                    ));
                    continue;
                }
            };
            let mut entries: Vec<_> = entries.filter_map(Result::ok).collect();
            entries.sort_unstable_by_key(|entry| entry.file_name());
            for entry in entries {
                if entry.file_name().to_string_lossy().starts_with('.') {
                    continue;
                }
                let path = entry.path();
                if roots.contains(path.as_path()) {
                    continue;
                }
                if entry.file_type().is_ok_and(|t| t.is_dir()) {
                    if folder.recursive {
                        dirs.push(path);
                    }
                    continue;
                }
                let Some(torrent) = descriptor(&path) else {
                    continue;
                };
                let Some(relative) = path.strip_prefix(root).ok().and_then(Path::to_str) else {
                    continue;
                };
                match read_drop(folder, relative, torrent, default, now) {
                    Ok(file) => files.push(file),
                    Err(item) => history.push(*item),
                }
            }
        }
    }
    (files, history)
}

fn same_file(a: &Metadata, b: &Metadata) -> bool {
    a.dev() == b.dev()
        && a.ino() == b.ino()
        && a.len() == b.len()
        && a.modified().ok() == b.modified().ok()
}

fn read_drop(
    folder: &WatchFolder,
    relative: &str,
    torrent: bool,
    default: &str,
    now: SystemTime,
) -> Result<DropFile, Box<WatchImport>> {
    let path = Path::new(&folder.path).join(relative);
    let failure = |message: String| Box::new(WatchImport::new(folder, relative, "failed", message));
    let skipped = |message: &str| Box::new(WatchImport::new(folder, relative, "skipped", message));
    let metadata = fs::symlink_metadata(&path).map_err(|e| failure(e.to_string()))?;
    if !metadata.is_file() {
        return Err(skipped(
            "The drop is not a regular file. Desktop does not follow links.",
        ));
    }
    let modified = metadata.modified().map_err(|e| failure(e.to_string()))?;
    if now.duration_since(modified).unwrap_or_default() < SETTLE {
        return Err(skipped("Waiting for the file to finish being written."));
    }
    if metadata.len() > MAX_DESCRIPTOR {
        return Err(skipped("The descriptor is larger than 10 MiB."));
    }
    let route = route(folder, relative, default).map_err(failure)?;
    let mut data = Vec::new();
    let reader = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(&path)
        .map_err(|e| failure(e.to_string()))?;
    if !same_file(
        &reader.metadata().map_err(|e| failure(e.to_string()))?,
        &metadata,
    ) {
        return Err(skipped("The dropped file changed during import."));
    }
    reader
        .take(MAX_DESCRIPTOR + 1)
        .read_to_end(&mut data)
        .map_err(|e| failure(e.to_string()))?;
    if data.len() as u64 > MAX_DESCRIPTOR {
        return Err(skipped("The descriptor is larger than 10 MiB."));
    }
    let (source, hash) = if torrent {
        let info =
            TorrentInfo::parse(&data).map_err(|e| skipped(&format!("Invalid torrent: {e}")))?;
        (
            AddSource::Torrent {
                bytes: data,
                hash: info.hash,
            },
            info.hash,
        )
    } else {
        let text =
            std::str::from_utf8(&data).map_err(|_| skipped("The magnet file must be UTF-8."))?;
        let uri = text
            .lines()
            .map(str::trim)
            .find(|s| !s.is_empty())
            .unwrap_or_default();
        let magnet = Magnet::parse(uri).map_err(|e| skipped(&format!("Invalid magnet: {e}")))?;
        (
            AddSource::Uri {
                uri: uri.to_owned(),
                hash: Some(magnet.hash),
            },
            magnet.hash,
        )
    };
    let mut options = vec![LoadOption::Custom(
        "addtime".into(),
        blackbird_core::log::unix_now().to_string(),
    )];
    if !route.destination.is_empty() {
        options.push(LoadOption::Directory(route.destination.clone()));
    }
    if !route.completed.is_empty() {
        options.push(LoadOption::Custom(
            "rstorrent.move_to".into(),
            route.completed.clone(),
        ));
    }
    if !route.label.is_empty() {
        options.push(LoadOption::Label(route.label.clone()));
    }
    if !folder.tags.is_empty() {
        options.push(LoadOption::Custom(
            "rstorrent.tags".into(),
            folder.tags.clone(),
        ));
    }
    Ok(DropFile {
        folder: folder.clone(),
        relative: relative.into(),
        metadata,
        hash,
        route,
        request: AddRequest {
            source,
            options,
            start: folder.start,
            priorities: Vec::new(),
        },
    })
}

fn finish(file: &DropFile) -> Result<(), String> {
    let path = file.path();
    let metadata = fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
    if !same_file(&file.metadata, &metadata) {
        return Err("The dropped file changed during import.".into());
    }
    if file.folder.trash {
        return trash::delete(&path).map_err(|e| e.to_string());
    }
    let mut dest = Path::new(&file.folder.path).to_owned();
    let relative = Path::new(&file.relative);
    for component in Path::new(".added")
        .join(relative.parent().unwrap_or(Path::new("")))
        .components()
    {
        dest.push(component);
        if let Err(e) = fs::create_dir(&dest)
            && e.kind() != io::ErrorKind::AlreadyExists
        {
            return Err(e.to_string());
        }
        if !fs::symlink_metadata(&dest)
            .map_err(|e| e.to_string())?
            .is_dir()
        {
            return Err(format!("{} must be a real directory", dest.display()));
        }
    }
    let base = relative.file_name().unwrap_or_default();
    let stem = relative.file_stem().unwrap_or_default().to_string_lossy();
    let ext = relative.extension().unwrap_or_default().to_string_lossy();
    for n in 1.. {
        let target = if n == 1 {
            dest.join(base)
        } else {
            dest.join(format!("{stem} ({n}).{ext}"))
        };
        match super::extract::rename_no_replace(&path, &target) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    unreachable!()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn magnet(path: &Path) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            path,
            "magnet:?xt=urn:btih:0000000000000000000000000000000000000001\n",
        )
        .unwrap();
    }

    #[test]
    fn recursive_preview_and_archive_keep_relative_layout_and_collisions() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let rule = WatchFolder {
            server: "seedbox".into(),
            path: root.to_string_lossy().into_owned(),
            destination: "/staging".into(),
            completed: "/finished".into(),
            recursive: true,
            mirror: true,
            auto_label: true,
            ..WatchFolder::default()
        };
        let rel = "TV/Series/episode.MAGNET";
        let path = root.join(rel);
        magnet(&path);
        let expected = WatchRoute {
            destination: "/staging/TV/Series".into(),
            completed: "/finished/TV/Series".into(),
            label: "TV/Series".into(),
        };
        assert_eq!(route(&rule, rel, "").unwrap(), expected);
        assert!(route(&rule, "../outside.magnet", "").is_err());
        assert!(route(&rule, ".added/episode.magnet", "").is_err());
        let (early, skipped) = scan(
            std::slice::from_ref(&rule),
            "seedbox",
            "",
            SystemTime::now(),
        );
        assert!(early.is_empty());
        assert_eq!(skipped[0].status, "skipped");
        let future = SystemTime::now() + SETTLE * 2;
        let (drops, history) = scan(std::slice::from_ref(&rule), "seedbox", "", future);
        assert!(history.is_empty());
        assert_eq!(drops.len(), 1);
        assert!(drops[0].request.options.contains(&LoadOption::Custom(
            "rstorrent.move_to".into(),
            expected.completed
        )));
        assert!(
            path.exists(),
            "scanning must not consume an unconfirmed file"
        );
        let existing = root.join(".added").join(rel);
        fs::create_dir_all(existing.parent().unwrap()).unwrap();
        fs::write(&existing, "keep this").unwrap();
        finish(&drops[0]).unwrap();
        assert!(!path.exists());
        assert_eq!(fs::read_to_string(&existing).unwrap(), "keep this");
        assert!(existing.with_file_name("episode (2).MAGNET").is_file());
        assert!(scan(&[rule], "seedbox", "", future).0.is_empty());
    }

    #[test]
    fn inner_rule_owns_the_drop_and_uses_its_explicit_label() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let parent = WatchFolder {
            server: "main".into(),
            path: root.to_string_lossy().into_owned(),
            recursive: true,
            ..WatchFolder::default()
        };
        let inner_path = root.join("inside");
        let inner = WatchFolder {
            path: inner_path.to_string_lossy().into_owned(),
            auto_label: true,
            label: "explicit".into(),
            ..parent.clone()
        };
        magnet(&inner_path.join("Music/record.magnet"));
        let (drops, _) = scan(
            &[parent, inner.clone()],
            "main",
            "",
            SystemTime::now() + SETTLE * 2,
        );
        assert_eq!(drops.len(), 1);
        assert_eq!(drops[0].folder, inner);
        assert_eq!(drops[0].route.label, "explicit");
        fs::write(drops[0].path(), "replacement").unwrap();
        assert!(finish(&drops[0]).is_err());
        assert!(drops[0].path().exists());
    }
}
