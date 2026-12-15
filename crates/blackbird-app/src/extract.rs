//! The desktop owns its local AutoExtract jobs. The Go server embeds the
//! same archive worker. Neither implementation sends commands to a remote shell.

use std::collections::HashMap;
use std::ffi::CString;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, symlink};
use std::os::unix::process::CommandExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use blackbird_core::rows::FileRow;
use blackbird_core::{InfoHash, Profile};
use gpui::Context;
use rtorrent_rpc::{Call, Client, Value};
use serde::{Deserialize, Serialize};

use super::Shell;

const WORKER: &str = include_str!("../../../web/internal/extract/worker.sh");
const MARKER: &str = ".blackbird-extraction";
const WAITING: &str = "Waiting for the torrent's final move";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExtractPrefs {
    pub enabled: bool,
    pub since: i64,
    pub directory: String,
    pub labels: String,
    pub by_label: bool,
    pub by_torrent: bool,
}

impl Default for ExtractPrefs {
    fn default() -> Self {
        Self {
            enabled: false,
            since: 0,
            directory: String::new(),
            labels: String::new(),
            by_label: false,
            by_torrent: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtractJob {
    pub id: String,
    pub server: String,
    pub hash: String,
    pub name: String,
    pub indexes: Vec<usize>,
    pub state: String,
    pub message: String,
    pub outputs: Vec<String>,
    pub updated: i64,
    #[serde(default)]
    pub wait_since: i64,
    pub automatic: bool,
}

#[derive(Default)]
pub(super) struct ExtractRuntime {
    clients: HashMap<String, (Profile, Client)>,
    scans: HashMap<String, Instant>,
    busy: bool,
}

impl ExtractRuntime {
    pub(super) fn connect(&mut self, profile: &Profile, password: Option<&str>) {
        self.clients.remove(&profile.name);
        self.scans.remove(&profile.name);
        if profile.local_paths().any()
            && let Ok(client) = profile.client(password, Some(Duration::from_secs(15)))
        {
            self.clients
                .insert(profile.name.clone(), (profile.clone(), client));
        }
    }
}

fn now() -> i64 {
    blackbird_core::log::unix_now()
}

fn job(
    server: &str,
    hash: &str,
    name: String,
    mut indexes: Vec<usize>,
    finished: Option<i64>,
) -> ExtractJob {
    indexes.sort_unstable();
    indexes.dedup();
    let id = match finished {
        Some(time) => format!("{server}:{hash}:auto:{time}"),
        None => format!("{server}:{hash}:manual:{indexes:?}"),
    };
    ExtractJob {
        id,
        server: server.into(),
        hash: hash.into(),
        name,
        indexes,
        state: "queued".into(),
        message: String::new(),
        outputs: Vec::new(),
        updated: now(),
        wait_since: 0,
        automatic: finished.is_some(),
    }
}

impl Shell {
    pub(super) fn request_extraction(
        &mut self,
        hash: InfoHash,
        indexes: Vec<usize>,
        cx: &mut Context<Self>,
    ) {
        let Some(profile) = self.profile.as_ref() else {
            return;
        };
        if !self.extraction.clients.contains_key(&profile.name) {
            self.toast(
                "This profile does not have access to the torrent's files",
                true,
            );
            return;
        }
        if self.state.extract.directory.is_empty() {
            self.toast(
                "Choose an output folder in Settings → Transfers → AutoExtract",
                true,
            );
            return;
        }
        let entry = {
            let store = self.store.read().unwrap();
            store
                .id(&hash)
                .filter(|&id| store.hot(id).has(blackbird_core::store::flag::COMPLETE))
                .map(|id| {
                    job(
                        &profile.name,
                        &hash.to_string(),
                        store.cold(id).name.to_string(),
                        indexes,
                        None,
                    )
                })
        };
        let Some(entry) = entry else {
            self.toast("Finish the torrent before extracting its archives", true);
            return;
        };
        let server = entry.server.clone();
        self.insert_extraction(entry, true);
        self.extract_changed(cx);
        self.toast("Extraction queued", false);
        self.tick_extraction(&server, cx);
        cx.notify();
    }

    fn insert_extraction(&mut self, entry: ExtractJob, replace: bool) {
        if let Some(previous) = self
            .state
            .extract_jobs
            .iter_mut()
            .find(|j| j.id == entry.id)
        {
            if replace && matches!(previous.state.as_str(), "done" | "failed" | "skipped") {
                *previous = entry;
            }
        } else {
            self.state.extract_jobs.push(entry);
        }
    }

    pub(super) fn retry_extraction(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(entry) = self
            .state
            .extract_jobs
            .iter_mut()
            .find(|j| j.id == id && j.state == "failed")
        else {
            return;
        };
        entry.state = "queued".into();
        entry.automatic = false;
        entry.message.clear();
        entry.updated = now();
        entry.wait_since = 0;
        let server = entry.server.clone();
        self.extract_changed(cx);
        self.tick_extraction(&server, cx);
    }

    fn extract_changed(&mut self, cx: &mut Context<Self>) {
        self.save_state();
        if let Some((window, _)) = &self.settings {
            let jobs = self.state.extract_jobs.clone();
            window.update(cx, |window, cx| window.set_extract_jobs(jobs, cx));
        }
    }

    pub(super) fn tick_extraction(&mut self, server: &str, cx: &mut Context<Self>) {
        let Some((profile, client)) = self.extraction.clients.get(server).cloned() else {
            return;
        };
        let prefs = self.state.extract.clone();
        if self.extraction.busy || prefs.directory.is_empty() {
            return;
        }
        let index = self.state.extract_jobs.iter().position(|j| {
            j.server == server
                && (!j.automatic || prefs.enabled)
                && (matches!(j.state.as_str(), "queued" | "running")
                    || j.state == "waiting" && now() - j.updated >= 5)
        });
        if let Some(index) = index {
            let job = &mut self.state.extract_jobs[index];
            job.state = "running".into();
            job.message = "Extracting archives".into();
            let job = job.clone();
            self.extraction.busy = true;
            self.extract_changed(cx);
            let task = cx.background_executor().spawn(async move {
                let outcome = extract_torrent(&profile, &client, &prefs, &job).await;
                (job.id, outcome)
            });
            cx.spawn(async move |this, cx| {
                let (id, outcome) = task.await;
                let _ = this.update(cx, |this, cx| {
                    this.extraction.busy = false;
                    if let Some(entry) = this.state.extract_jobs.iter_mut().find(|j| j.id == id) {
                        entry.updated = now();
                        match outcome {
                            Ok(paths) if paths.is_empty() && entry.automatic => {
                                entry.state = "skipped".into();
                                entry.message.clear();
                            }
                            Ok(paths) if !paths.is_empty() => {
                                entry.state = "done".into();
                                entry.message.clear();
                                entry.outputs = paths;
                                this.toast("Extraction complete", false);
                            }
                            Ok(_) => {
                                entry.state = "failed".into();
                                entry.message =
                                    "No completed ZIP or RAR archives in the selection".into();
                                this.toast(
                                    "No completed ZIP or RAR archives in the selection",
                                    true,
                                );
                            }
                            Err(message) if message == WAITING => {
                                entry.state = "waiting".into();
                                entry.message = message;
                                if entry.wait_since == 0 {
                                    entry.wait_since = entry.updated;
                                } else if entry.updated - entry.wait_since >= 300 {
                                    entry.state = "failed".into();
                                    entry.message = "The final move is still pending. Check Move data or the torrent's log, then retry.".into();
                                }
                            }
                            Err(message) => {
                                entry.state = "failed".into();
                                entry.message = message.clone();
                                this.toast(format!("Extraction failed: {message}"), true);
                            }
                        }
                    }
                    if let Some(entry) = this.state.extract_jobs.iter().find(|entry| entry.id==id && matches!(entry.state.as_str(),"done"|"failed")) {
                        let level=if entry.state=="failed" {"error"} else {"info"};
                        let mut record=super::support_view::Entry::new("Automation",level,&entry.server,"AutoExtract job outcome",
                          &format!("AutoExtract · {} · {} — {}",entry.name,entry.state,entry.message));
                        record.hash=Some(entry.hash.clone());
                        record.job=Some(entry.id.clone());
                        this.support_journal.append(record);
                    }
                    this.extract_changed(cx);
                    cx.notify();
                });
            })
            .detach();
            return;
        }
        if !prefs.enabled
            || self
                .extraction
                .scans
                .get(server)
                .is_some_and(|t| t.elapsed() < Duration::from_secs(5))
        {
            return;
        }
        self.extraction
            .scans
            .insert(server.to_owned(), Instant::now());
        let server = server.to_owned();
        let since = prefs.since;
        let task = cx
            .background_executor()
            .spawn(async move { scan(&client, &server, &prefs).await });
        cx.spawn(async move |this, cx| {
            if let Ok(jobs) = task.await {
                let _ = this.update(cx, |this, cx| {
                    if !this.state.extract.enabled || this.state.extract.since != since {
                        return;
                    }
                    let count = this.state.extract_jobs.len();
                    for job in jobs {
                        this.insert_extraction(job, false);
                    }
                    if this.state.extract_jobs.len() != count {
                        this.extract_changed(cx);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }
}

async fn scan(
    client: &Client,
    server: &str,
    prefs: &ExtractPrefs,
) -> Result<Vec<ExtractJob>, rtorrent_rpc::Error> {
    let values = client
        .call(
            "d.multicall2",
            [
                "",
                "complete",
                "d.hash=",
                "d.name=",
                "d.custom1=",
                "d.timestamp.finished=",
            ]
            .into_iter()
            .map(Value::from)
            .collect(),
        )
        .await?;
    let labels: Vec<_> = prefs
        .labels
        .split(',')
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .collect();
    Ok(values
        .into_array()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|v| {
            let row = v.into_array()?;
            let finished = row.get(3)?.as_i64()?;
            let label = row.get(2)?.as_str()?;
            if finished <= prefs.since || (!labels.is_empty() && !labels.contains(&label)) {
                return None;
            }
            Some(job(
                server,
                &row.first()?.as_str()?.to_ascii_uppercase(),
                row.get(1)?.as_str()?.into(),
                Vec::new(),
                Some(finished),
            ))
        })
        .collect())
}

fn first(path: &str) -> Option<(&str, &'static str)> {
    let lower = path.to_ascii_lowercase();
    if let Some(base) = lower.strip_suffix(".rar") {
        if let Some((stem, digits)) = base.rsplit_once(".part")
            && !digits.is_empty()
            && digits.bytes().all(|c| c.is_ascii_digit())
        {
            return (digits.parse::<usize>().ok()? == 1).then(|| (&path[..stem.len()], "rar"));
        }
        return Some((&path[..base.len()], "rar"));
    }
    lower
        .strip_suffix(".zip")
        .map(|base| (&path[..base.len()], "zip"))
}

fn same_set(first: &str, other: &str) -> bool {
    let first = first.to_ascii_lowercase();
    let other = other.to_ascii_lowercase();
    if first == other {
        return true;
    }
    let (Some(a), Some(b)) = (first.strip_suffix(".rar"), other.strip_suffix(".rar")) else {
        return first.strip_suffix(".rar").is_some_and(|a| {
            other.rsplit_once(".r").is_some_and(|(b, digits)| {
                a == b && digits.len() == 2 && digits.bytes().all(|c| c.is_ascii_digit())
            })
        });
    };
    matches!((a.rsplit_once(".part"), b.rsplit_once(".part")), (Some((a, _)), Some((b, n))) if a == b && !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
}

fn component(value: &str) -> String {
    let value: String = value
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '/' | '\\' | ':') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let value = value.trim();
    if matches!(value, "" | "." | "..") {
        return "extracted".into();
    }
    value
        .char_indices()
        .take_while(|(i, c)| i + c.len_utf8() <= 140)
        .map(|(_, c)| c)
        .collect()
}

async fn extract_torrent(
    profile: &Profile,
    client: &Client,
    prefs: &ExtractPrefs,
    job: &ExtractJob,
) -> Result<Vec<String>, String> {
    let h = job.hash.as_str();
    let calls = [
        Call::new("d.complete", vec![h.into()]),
        Call::new("d.directory", vec![h.into()]),
        Call::new("d.is_multi_file", vec![h.into()]),
        Call::new("d.name", vec![h.into()]),
        Call::new("d.custom1", vec![h.into()]),
        Call::new("d.custom", vec![h.into(), "rstorrent.move_to".into()]),
        Call::new("d.custom", vec![h.into(), "rstorrent.move_error".into()]),
        Call::new("directory.default", vec!["".into()]),
    ];
    let reply = client
        .multicall(&calls)
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    let at = |index: usize| reply.get(index).and_then(Value::as_str).unwrap_or_default();
    let number = |index: usize| reply.get(index).and_then(Value::as_i64).unwrap_or(0);
    if number(0) == 0 {
        return Err("Finish the torrent before extracting its archives".into());
    }
    if !at(5).is_empty() {
        return Err(WAITING.into());
    }
    if job.automatic && !at(6).is_empty() && at(6) != at(1) {
        return Err("The final move failed. Move the files first, then use Extract now.".into());
    }
    let paths = profile.local_paths();
    let mut roots: Vec<_> = profile
        .download_roots
        .iter()
        .filter_map(|r| paths.to_local(r))
        .collect();
    roots.extend(profile.path_map.iter().map(|map| PathBuf::from(&map.local)));
    if roots.is_empty()
        && let Some(root) = paths.to_local(at(7))
    {
        roots.push(root);
    }
    let roots: Vec<_> = roots
        .into_iter()
        .filter(|p| p.is_absolute())
        .filter_map(|p| p.canonicalize().ok())
        .filter(|p| p.is_dir() && p.parent().is_some())
        .collect();
    let root = Path::new(&prefs.directory);
    if !root.is_absolute() {
        return Err("Choose an absolute output folder".into());
    }
    let output = root
        .canonicalize()
        .map_err(|e| format!("Output folder: {e}"))?;
    if !output.is_dir() {
        return Err("The output path is not a folder".into());
    }
    let files = client
        .files::<FileRow>(h)
        .await
        .map_err(|e| e.to_string())?;
    let local = |file: &FileRow| -> Result<PathBuf, String> {
        let relative = if number(2) != 0 { &file.path } else { at(3) };
        if !Path::new(relative)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
            || relative.is_empty()
        {
            return Err("The torrent lists a file outside its folder".into());
        }
        let remote = format!("{}/{}", at(1).trim_end_matches('/'), relative);
        let local = paths
            .to_local(&remote)
            .ok_or("The archive is not mapped on this machine")?;
        let info = local
            .symlink_metadata()
            .map_err(|e| format!("Archive volume {relative}: {e}"))?;
        if !info.is_file()
            || info.len() != file.size_bytes
            || file.priority == 0
            || file.completed_chunks < file.size_chunks
        {
            return Err(format!(
                "Archive volume {relative} is incomplete or not a regular file"
            ));
        }
        let path = local.canonicalize().map_err(|e| e.to_string())?;
        if !roots.iter().any(|r| path.starts_with(r)) {
            return Err("The archive is outside this profile's download roots".into());
        }
        Ok(path)
    };
    let mut groups = Vec::new();
    if prefs.by_label && !at(4).is_empty() {
        groups.push(at(4));
    }
    if prefs.by_torrent {
        groups.push(at(3));
    }
    let names: Vec<_> = files
        .iter()
        .map(|f| if number(2) == 0 { at(3) } else { &f.path })
        .collect();
    let mut outputs = Vec::new();
    for (i, file) in files.iter().enumerate() {
        let Some((title, format)) = first(names[i]) else {
            continue;
        };
        if file.priority == 0 || file.completed_chunks < file.size_chunks {
            continue;
        }
        if !job.indexes.is_empty()
            && !job.indexes.contains(&i)
            && (format != "rar"
                || !job
                    .indexes
                    .iter()
                    .any(|&j| names.get(j).is_some_and(|s| same_set(names[i], s))))
        {
            continue;
        }
        let source = local(file)?;
        let mut volumes = vec![source.clone()];
        if format == "rar" {
            for (j, sibling) in files.iter().enumerate() {
                if i != j && same_set(names[i], names[j]) {
                    volumes.push(local(sibling)?);
                }
            }
        }
        let name = Path::new(title)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        let path = materialize(
            &output,
            &groups,
            name,
            format,
            &source,
            &volumes,
            &format!("{}\n{}", h, names[i]),
        )?;
        outputs.push(path.display().to_string());
    }
    Ok(outputs)
}

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn materialize(
    root: &Path,
    groups: &[&str],
    title: &str,
    format: &str,
    first: &Path,
    volumes: &[PathBuf],
    key: &str,
) -> Result<PathBuf, String> {
    let io = |e: std::io::Error| e.to_string();
    let mut parent = root.to_path_buf();
    for group in groups {
        parent.push(component(group));
        mkdir_private(&parent)
            .or_else(|e| {
                if e.kind() == std::io::ErrorKind::AlreadyExists {
                    Ok(())
                } else {
                    Err(e)
                }
            })
            .map_err(io)?;
        if !parent.symlink_metadata().map_err(io)?.is_dir() {
            return Err("An output folder is not a real directory".into());
        }
    }
    let destination = parent.join(component(title));
    let published = || {
        let target = destination.join(MARKER);
        destination.symlink_metadata().is_ok_and(|m| m.is_dir())
            && target
                .symlink_metadata()
                .is_ok_and(|m| m.is_file() && m.len() == key.len() as u64)
            && fs::read_to_string(target).is_ok_and(|value| value == key)
    };
    if published() {
        return Ok(destination);
    }
    if destination.symlink_metadata().is_ok() {
        return Err("The extraction destination already exists".into());
    }
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let work = loop {
        let path = parent.join(format!(
            ".blackbird-extract-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        match mkdir_private(&path) {
            Ok(()) => break Scratch(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    };
    let input = work.0.join("input");
    let output = work.0.join("output");
    mkdir_private(&input).map_err(io)?;
    mkdir_private(&output).map_err(io)?;
    for volume in volumes {
        symlink(
            volume,
            input.join(volume.file_name().ok_or("Invalid archive filename")?),
        )
        .map_err(io)?;
    }
    let log = work.0.join("worker.log");
    let stderr = File::create(&log).map_err(io)?;
    let mut child = Command::new("/bin/sh")
        .args(["-c", WORKER, "blackbird-extract"])
        .arg(input.join(first.file_name().ok_or("Invalid archive filename")?))
        .arg(&output)
        .arg(format)
        .current_dir(&output)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(stderr)
        .process_group(0)
        .spawn()
        .map_err(io)?;
    let deadline = Instant::now() + Duration::from_secs(7200);
    let exit = loop {
        if let Some(exit) = child.try_wait().map_err(io)? {
            break exit;
        }
        if Instant::now() >= deadline {
            // SAFETY: the spawned worker is the leader of its own process group.
            unsafe {
                libc::kill(-(child.id() as i32), libc::SIGKILL);
            }
            let _ = child.wait();
            return Err("Extraction timed out".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    if !exit.success() {
        let mut message = Vec::new();
        if let Ok(file) = File::open(log) {
            let _ = file.take(4096).read_to_end(&mut message);
        }
        return Err(format!(
            "{}: {exit} {}",
            first.display(),
            String::from_utf8_lossy(&message).trim()
        ));
    }
    let mut marker = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(output.join(MARKER))
        .map_err(io)?;
    marker.write_all(key.as_bytes()).map_err(io)?;
    drop(marker);
    match rename_no_replace(&output, &destination) {
        Ok(()) => Ok(destination),
        Err(_) if published() => Ok(destination),
        Err(e) => Err(format!("Publish extracted files: {e}")),
    }
}

fn mkdir_private(path: &Path) -> std::io::Result<()> {
    fs::DirBuilder::new().mode(0o700).create(path)
}

pub(super) fn rename_no_replace(from: &Path, to: &Path) -> std::io::Result<()> {
    let from = CString::new(from.as_os_str().as_bytes())?;
    let to = CString::new(to.as_os_str().as_bytes())?;
    // SAFETY: both paths are NUL-terminated and live through the call.
    #[cfg(target_os = "linux")]
    let result = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    #[cfg(target_os = "macos")]
    let result = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) };
    if result == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_sets_group_by_directory_and_first_volume() {
        assert_eq!(
            first("dir/Example.part001.RAR"),
            Some(("dir/Example", "rar"))
        );
        assert_eq!(first("dir/Example.part002.RAR"), None);
        assert!(same_set(
            "dir/Example.part001.RAR",
            "dir/example.part002.rar"
        ));
        assert!(same_set("dir/old.rar", "dir/old.r00"));
        assert!(!same_set("dir/old.rar", "another/old.r00"));
        assert_eq!(component("../some/label"), ".._some_label");
    }

    #[test]
    fn desktop_zip_publishes_once() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source");
        let output = dir.path().join("output");
        fs::create_dir(&source).unwrap();
        fs::create_dir(&output).unwrap();
        fs::write(source.join("data.txt"), "payload").unwrap();
        let archive = source.join("sample.zip");
        let tar = if cfg!(target_os = "macos") {
            "/usr/bin/tar"
        } else {
            "bsdtar"
        };
        let result = Command::new(tar)
            .current_dir(&source)
            .args(["-acf", "sample.zip", "data.txt"])
            .output();
        let result = match result {
            Ok(result) => result,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(e) => panic!("{e}"),
        };
        assert!(result.status.success(), "{:?}", result.stderr);
        let original = fs::read(&archive).unwrap();
        let volumes = [archive.clone()];
        let extract = |key| {
            materialize(
                &output,
                &["label"],
                "sample",
                "zip",
                &archive,
                &volumes,
                key,
            )
        };
        let dest = extract("hash\nsample.zip").unwrap();
        assert_eq!(fs::read(dest.join("data.txt")).unwrap(), b"payload");
        assert_eq!(extract("hash\nsample.zip").unwrap(), dest);
        assert!(extract("different\nsample.zip").is_err());
        assert_eq!(fs::read(archive).unwrap(), original);
    }
}
