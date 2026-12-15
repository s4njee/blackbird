//! Desktop operator journal and read-only installation checks.
use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use blackbird_core::engine::QueueOwnership;
use gpui::AppContext;
use serde::{Deserialize, Serialize};

use super::*;

const CAP: usize = 2000;
const FILE_LIMIT: u64 = 2 << 20;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Entry {
    pub at: i64,
    pub source: String,
    pub level: String,
    pub server: String,
    pub message: String,
    pub summary: String,
    pub hash: Option<String>,
    pub job: Option<String>,
    #[serde(default)]
    pub approximate: bool,
}

impl Entry {
    pub fn new(source: &str, level: &str, server: &str, summary: &str, message: &str) -> Self {
        Self {
            at: blackbird_core::log::unix_now(),
            source: source.into(),
            level: level.into(),
            server: clean(server),
            summary: summary.into(),
            message: clean(message),
            hash: None,
            job: None,
            approximate: false,
        }
    }

    pub fn safe_line(&self) -> String {
        format!(
            "{} UTC  {}  {}  {}",
            time(self.at, false),
            self.level,
            self.source,
            self.summary
        )
    }
}

pub fn time(at: i64, local: bool) -> String {
    jiff::Timestamp::from_second(at)
        .map(|ts| {
            ts.to_zoned(if local {
                jiff::tz::TimeZone::system()
            } else {
                jiff::tz::TimeZone::UTC
            })
            .strftime("%Y-%m-%d %H:%M:%S")
            .to_string()
        })
        .unwrap_or_default()
}

pub(crate) fn clean(text: &str) -> String {
    static URL: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r#"(?i)(?:[a-z][a-z0-9+.-]*://|magnet:\?)[^\s"'<>]+"#).unwrap()
    });
    static AUTH: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"(?i)\b(?:Basic|Bearer)\s+[a-z0-9._~+/=-]+").unwrap());
    static KEY: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r#"(?i)\b(authorization|cookie|password|passwd|passkey|token|secret|api[_-]?key|csrf)[=:][ \t]*(?:"[^"]*"|'[^']*'|[^\s,;]+)"#).unwrap()
    });
    let text = URL.replace_all(text, "[URL hidden]");
    let text = AUTH.replace_all(&text, "[credentials hidden]");
    let text = KEY.replace_all(&text, "${1}=[hidden]");
    text.chars().take(1024).map(|c| if c.is_control()|| matches!(c, '\u{200b}'..='\u{200f}'|'\u{202a}'..='\u{202e}'|'\u{2060}'..='\u{206f}') { ' ' } else { c }).collect()
}

#[derive(Default)]
pub(super) struct Journal {
    path: Option<PathBuf>,
    items: VecDeque<Entry>,
    error: bool,
    seen: Option<Instant>,
}

impl Journal {
    pub fn open(path: PathBuf) -> Self {
        let mut journal = Self {
            path: Some(path.clone()),
            ..Self::default()
        };
        for file in [path.with_extension("system-log.1"), path.clone()] {
            let reader = match File::open(file) {
                Ok(file) => BufReader::new(file.take(FILE_LIMIT + 8192)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(_) => {
                    journal.error = true;
                    continue;
                }
            };
            for line in reader.lines().map_while(Result::ok) {
                if let Ok(entry) = serde_json::from_str::<Entry>(&line) {
                    journal.remember(entry);
                }
            }
        }
        // Separate a partially written final record from the next append after a crash.
        if let Ok(mut file) = OpenOptions::new().read(true).append(true).open(&path)
            && file.metadata().is_ok_and(|m| m.len() != 0)
        {
            let mut last = [0u8];
            let repaired = file
                .seek(SeekFrom::End(-1))
                .and_then(|_| file.read_exact(&mut last))
                .and_then(|_| {
                    if last[0] == b'\n' {
                        Ok(())
                    } else {
                        file.write_all(b"\n")
                    }
                });
            journal.error |= repaired.is_err();
        }
        journal
    }

    fn remember(&mut self, entry: Entry) {
        if self.items.len() == CAP {
            self.items.pop_front();
        }
        self.items.push_back(entry);
    }

    pub fn append(&mut self, entry: Entry) {
        self.error = self.write(&entry).is_err();
        self.remember(entry);
    }

    fn write(&self, entry: &Entry) -> std::io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)?;
        }
        let mut raw = serde_json::to_vec(entry)?;
        raw.push(b'\n');
        if path
            .metadata()
            .is_ok_and(|st| st.len() + raw.len() as u64 > FILE_LIMIT)
        {
            fs::rename(path, path.with_extension("system-log.1"))?;
        }
        OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(path)?
            .write_all(&raw)
    }
}

fn host_path(profile: &Profile) -> Option<PathBuf> {
    let socket = blackbird_core::managed::socket()?;
    (profile
        .url
        .strip_prefix("unix://")
        .is_some_and(|path| Path::new(path) == socket))
    .then(|| socket.with_file_name("rtorrent.log"))
}

fn tail(path: &Path) -> std::io::Result<Vec<Entry>> {
    let mut file = File::open(path)?;
    let stat = file.metadata()?;
    const BYTES: u64 = 128 << 10;
    file.seek(SeekFrom::Start(stat.len().saturating_sub(BYTES)))?;
    let mut reader = BufReader::new(file.take(BYTES));
    if stat.len() > BYTES {
        let _ = reader.read_until(b'\n', &mut Vec::new());
    }
    let mut data = Vec::new();
    reader.read_to_end(&mut data)?;
    let at = stat
        .modified()?
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let mut out: Vec<_> = String::from_utf8_lossy(&data)
        .lines()
        .rev()
        .filter(|s| !s.trim().is_empty())
        .take(200)
        .map(|line| {
            let lower = line.to_ascii_lowercase();
            let level = if lower.contains("error")
                || lower.contains("fatal")
                || lower.contains("could not")
            {
                "error"
            } else if lower.contains("warn") {
                "warn"
            } else {
                "info"
            };
            let mut entry = Entry::new(
                "rTorrent host log",
                level,
                "",
                "Managed rTorrent output",
                line,
            );
            let parsed = line
                .split_whitespace()
                .next()
                .and_then(|s| s.parse::<jiff::Timestamp>().ok());
            entry.at = parsed.map_or(at, |t| t.as_second());
            entry.approximate = parsed.is_none();
            entry
        })
        .collect();
    out.reverse();
    Ok(out)
}

#[derive(Clone, Debug)]
pub(crate) struct Check {
    pub group: &'static str,
    pub label: String,
    pub status: &'static str,
    pub evidence: String,
    pub next: &'static str,
    pub private: String,
}

impl Check {
    fn new(
        group: &'static str,
        label: impl Into<String>,
        status: &'static str,
        evidence: impl Into<String>,
        next: &'static str,
    ) -> Self {
        Self {
            group,
            label: label.into(),
            status,
            evidence: evidence.into(),
            next,
            private: String::new(),
        }
    }

    fn private(mut self, value: &str) -> Self {
        self.private = clean(value);
        self
    }
}

const OK: &str = "No action needed.";

pub(crate) fn hook_check(count: Option<u8>) -> Check {
    match count {
        Some(2) => Check::new(
            "Automation",
            "Move-on-completion hooks",
            "Pass",
            "Both completion and hash-check hooks are registered.",
            OK,
        ),
        Some(n) => Check::new(
            "Automation",
            "Move-on-completion hooks",
            "Warning",
            format!(
                "{n} of 2 handlers are registered. This is normal before the first use of move-on-completion."
            ),
            "Save a move-on-completion setting or retry the affected import to install the hooks.",
        ),
        None => Check::new(
            "Automation",
            "Move-on-completion hooks",
            "Unavailable",
            "The handler registry could not be read through RPC.",
            "Check the connection and whether rTorrent exposes method.has_key.",
        ),
    }
}

fn dir_check(group: &'static str, label: impl Into<String>, dir: &Path) -> Check {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let shown = dir.to_string_lossy();
    if !dir.is_dir() || fs::read_dir(dir).is_err() {
        return Check::new(
            group,
            label,
            "Failure",
            "The directory is missing or cannot be read by this app.",
            "Check the configured path, permissions and mount.",
        )
        .private(&shown);
    }
    let write = CString::new(dir.as_os_str().as_bytes()).is_ok_and(|path| {
        // SAFETY: path owns a NUL-terminated byte string for the duration of this call.
        unsafe { libc::access(path.as_ptr(), libc::X_OK | libc::W_OK) == 0 }
    });
    if !write {
        return Check::new(
            group,
            label,
            "Warning",
            "The directory is visible but not writable.",
            "Check the mount and the desktop user's permissions.",
        )
        .private(&shown);
    }
    Check::new(
        group,
        label,
        "Pass",
        "The directory is accessible without writing a test file.",
        OK,
    )
    .private(&shown)
}

fn executable(name: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|paths| {
        std::env::split_paths(&paths).any(|dir| {
            fs::metadata(dir.join(name))
                .is_ok_and(|info| info.is_file() && info.permissions().mode() & 0o111 != 0)
        })
    })
}

fn connection_check(profile: Option<&Profile>, state: Option<&ConnectionState>) -> Check {
    match state {
        Some(ConnectionState::Connected(info)) => Check::new(
            "Daemon",
            "RPC connection",
            "Pass",
            "rTorrent responds over RPC.",
            OK,
        )
        .private(&format!(
            "rTorrent {} · {:?} RPC",
            info.client_version, info.protocol
        )),
        Some(ConnectionState::Reconnecting { error, .. }) => {
            let lower = error.to_ascii_lowercase();
            let (what, next) =
                if lower.contains("socket not found") || lower.contains("no such file") {
                    (
                        "The configured socket was not found.",
                        "Verify the socket path and that rTorrent is running.",
                    )
                } else if lower.contains("refused") {
                    (
                        "The RPC connection was refused.",
                        "Verify the RPC address and whether rTorrent is listening.",
                    )
                } else if lower.contains("permission")
                    || lower.contains("unauthoriz")
                    || lower.contains("401")
                    || lower.contains("403")
                {
                    (
                        "Access to RPC was denied.",
                        "Check the socket permissions, RPC account, or proxy.",
                    )
                } else if lower.contains("certificate") || lower.contains("tls") {
                    (
                        "TLS could not be verified.",
                        "Check the server certificate and hostname.",
                    )
                } else {
                    (
                        "The RPC connection is not ready.",
                        "Review the connection error and verify rTorrent is running.",
                    )
                };
            Check::new("Daemon", "RPC connection", "Failure", what, next).private(error)
        }
        _ if profile.is_none() => Check::new(
            "Daemon",
            "RPC connection",
            "Unavailable",
            "No daemon profile is connected.",
            "Connect to a server in Settings → Servers.",
        ),
        _ => Check::new(
            "Daemon",
            "RPC connection",
            "Warning",
            "The daemon connection is not ready yet.",
            "Wait for the connection or check the saved profile.",
        ),
    }
}

impl Shell {
    pub(super) fn support_event(
        &mut self,
        server: &str,
        ev: &Event,
        cx: &mut Context<Self>,
    ) -> bool {
        match ev {
            Event::SupportLog { entry, daemon } => {
                let source = if *daemon { "rTorrent RPC" } else { "Blackbird" };
                let mut row = Entry::new(
                    source,
                    entry.level.label(),
                    server,
                    if *daemon {
                        "Torrent status message from rTorrent"
                    } else {
                        "Blackbird engine event"
                    },
                    &entry.message,
                );
                row.at = entry.time;
                row.hash = entry.torrent.map(|hash| hash.to_string());
                self.support_journal.append(row);
            }
            Event::CommandDone { error, .. } if error.is_some() => {
                self.support_journal.append(Entry::new(
                    "Audit",
                    "error",
                    server,
                    "Torrent or daemon command failed",
                    error.as_deref().unwrap_or_default(),
                ));
            }
            Event::SupportHooks { id, count } => {
                if self
                    .support_probe
                    .as_ref()
                    .is_some_and(|(profile, req)| profile == server && req == id)
                {
                    self.support_probe = None;
                    if let Some((settings, _)) = &self.settings {
                        settings.update(cx, |w, cx| w.set_support_hooks(hook_check(*count), cx));
                    }
                }
                return true;
            }
            Event::Connection(ConnectionState::Reconnecting { .. }) => {
                if self
                    .settings
                    .as_ref()
                    .is_some_and(|(w, _)| w.read(cx).following_log())
                {
                    self.refresh_support_log(cx);
                }
            }
            Event::Stats(_)
                if self
                    .support_journal
                    .seen
                    .is_none_or(|t| t.elapsed() >= Duration::from_secs(3))
                    && self
                        .settings
                        .as_ref()
                        .is_some_and(|(settings, _)| settings.read(cx).following_log()) =>
            {
                self.refresh_support_log(cx);
            }
            _ => {}
        }
        false
    }

    pub(super) fn refresh_support_log(&mut self, cx: &mut Context<Self>) {
        self.support_journal.seen = Some(Instant::now());
        let entries: Vec<_> = self.support_journal.items.iter().cloned().collect();
        let retained = !self.support_journal.error;
        let path = self.profile.as_ref().and_then(host_path);
        let Some(settings) = self.settings.as_ref().map(|(w, _)| w.clone()) else {
            return;
        };
        let task=cx.background_spawn(async move {
            let mut entries=entries;
            let host=match path {
                Some(path) => match tail(&path) {
                    Ok(rows)=>{entries.extend(rows);"Showing recent output from the managed rTorrent."}
                    Err(_)=>"The managed rTorrent log is not readable yet.",
                },
                None=>"External rTorrent host logs are not available. RPC messages are shown separately.",
            };
            entries.reverse();
            entries.sort_by_key(|entry| std::cmp::Reverse(entry.at));
            (entries,host)
        });
        cx.spawn(async move |_, cx| {
            let (rows, host) = task.await;
            settings.update(cx, |w, cx| w.set_support_log(rows, host, retained, cx));
        })
        .detach();
    }

    pub(super) fn check_support(&mut self, cx: &mut Context<Self>) {
        let Some(settings) = self.settings.as_ref().map(|(w, _)| w.clone()) else {
            return;
        };
        let profile = self.profile.clone();
        let connected = matches!(self.connection, Some(ConnectionState::Connected(_)));
        let mut checks = vec![connection_check(profile.as_ref(), self.connection.as_ref())];
        match Config::load(&self.config_path) {
            Ok(_) => checks.push(Check::new(
                "Daemon",
                "Desktop configuration",
                "Pass",
                "The profiles file can be read.",
                OK,
            )),
            Err(error) => checks.push(
                Check::new(
                    "Daemon",
                    "Desktop configuration",
                    "Failure",
                    "The profiles file could not be read.",
                    "Check the file permissions and syntax.",
                )
                .private(&error.to_string()),
            ),
        }
        let attached = profile
            .as_ref()
            .map(|p| p.name.as_str())
            .unwrap_or_default();
        let watch: Vec<_> = self
            .state
            .watch_folders
            .iter()
            .filter(|f| f.server == attached)
            .map(|f| f.path.clone())
            .collect();
        let default = self.global.default_dir.clone();
        let output = self.state.extract.directory.clone();
        let mode = self
            .state
            .transfer_schedules
            .get(attached)
            .filter(|s| s.enabled)
            .map(|s| {
                format!(
                    "{} · {}",
                    s.title(s.mode(jiff::Timestamp::now())),
                    s.timezone
                )
            });
        checks.push(match mode {
            Some(mode) => Check::new(
                "Automation",
                "Transfer scheduler",
                if connected { "Pass" } else { "Warning" },
                "The weekly schedule is enabled for this profile.",
                "The desktop must be connected for the schedule to run.",
            )
            .private(&mode),
            None => Check::new(
                "Automation",
                "Transfer scheduler",
                "Unavailable",
                "The weekly schedule is disabled.",
                "Enable it in Settings → Schedule if desired.",
            ),
        });
        checks.push(
            match self
                .engine
                .as_ref()
                .map(|e| e.queue_ownership())
                .unwrap_or_default()
            {
                QueueOwnership::This => Check::new(
                    "Automation",
                    "Download queue",
                    "Pass",
                    "This desktop engine owns the download queue.",
                    OK,
                ),
                QueueOwnership::Other => Check::new(
                    "Automation",
                    "Download queue",
                    "Warning",
                    "Another Blackbird process owns the queue.",
                    "Manage the queue on its owner.",
                ),
                QueueOwnership::None if self.state.queue.enabled => Check::new(
                    "Automation",
                    "Download queue",
                    "Warning",
                    "Queueing is enabled, but no owner is visible.",
                    "Check the daemon connection and refresh.",
                ),
                _ => Check::new(
                    "Automation",
                    "Download queue",
                    "Unavailable",
                    "The download queue is disabled.",
                    "Enable it in Settings → Transfers if desired.",
                ),
            },
        );
        checks.push(if !connected|| self.global.listen_port<=0 {
            Check::new("Network","Incoming peer port","Unavailable","rTorrent has not reported an active peer port.","Check the daemon connection.")
        } else if self.incoming_seen.is_some_and(|instant|instant.elapsed()<Duration::from_secs(3600)) {
            Check::new("Network","Incoming peer port","Pass","An incoming peer was seen in the past hour.",OK)
        } else {
            Check::new("Network","Incoming peer port","Warning","No recent incoming peer was observed. This does not prove the port is closed.","Check firewall and port forwarding. No external checker is configured for desktop.").private(&format!("Port {}",self.global.listen_port))
        });
        self.support_probe = if connected {
            self.profile
                .as_ref()
                .zip(self.engine.as_ref())
                .map(|(p, e)| (p.name.clone(), e.send(Action::InspectSupportHooks, vec![])))
        } else {
            None
        };
        settings.update(cx, |w, cx| {
            w.start_support_check(self.support_probe.is_some(), cx)
        });
        let task = cx.background_spawn(async move {
            if let Some(p) = profile {
                let paths = p.local_paths();
                if !paths.any() {
                    checks.push(Check::new(
                        "Storage",
                        "Shared daemon storage",
                        "Unavailable",
                        "RPC access does not make torrent data available on this computer.",
                        "Add a local filesystem mapping in Settings → Servers.",
                    ));
                } else if !default.is_empty() {
                    match paths.to_local(&default) {
                        Some(local) => {
                            checks.push(dir_check("Storage", "Daemon download directory", &local))
                        }
                        None => checks.push(
                            Check::new(
                                "Storage",
                                "Daemon download directory",
                                "Unavailable",
                                "No mapping covers the daemon's default directory.",
                                "Add a mapping for the daemon's download path.",
                            )
                            .private(&default),
                        ),
                    }
                }
                for (i, map) in p.path_map.iter().enumerate() {
                    checks.push(dir_check(
                        "Storage",
                        format!("Shared mount {}", i + 1),
                        Path::new(&map.local),
                    ));
                }
            }
            if watch.is_empty() {
                checks.push(Check::new(
                    "Automation",
                    "Watch folders",
                    "Unavailable",
                    "No local watch folders are configured for this profile.",
                    "Add a rule in Settings → Transfers if desired.",
                ));
            }
            for (i, path) in watch.iter().enumerate() {
                checks.push(dir_check(
                    "Automation",
                    format!("Watch folder {}", i + 1),
                    Path::new(path),
                ));
            }
            if !output.is_empty() {
                checks.push(dir_check(
                    "Storage",
                    "AutoExtract output",
                    Path::new(&output),
                ));
            }
            for (label, name) in [("ZIP extraction", "bsdtar"), ("RAR extraction", "unrar")] {
                checks.push(if executable(name) {
                    Check::new(
                        "Automation",
                        label,
                        "Pass",
                        format!("{name} is executable on this computer."),
                        OK,
                    )
                } else {
                    Check::new(
                        "Automation",
                        label,
                        "Unavailable",
                        format!("{name} is not on the desktop app's PATH."),
                        "Install the required tool and refresh.",
                    )
                });
            }
            checks
        });
        cx.spawn(async move |_, cx| {
            let checks = task.await;
            settings.update(cx, |w, cx| w.set_support_checks(checks, cx));
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restart_retains_and_redacts_an_automation_failure() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("ui.system-log");
        let entry = Entry::new(
            "Automation",
            "error",
            "private server name",
            "Watch folder import",
            "Could not read /private/watch at https://user:p455@tracker.example/?passkey=secret; token=raw-secret",
        );
        let mut journal = Journal::open(path.clone());
        journal.append(entry);
        drop(journal);
        let restored = Journal::open(path);
        let row = restored.items.back().unwrap();
        assert!(row.message.contains("/private/watch"));
        for hidden in ["p455", "tracker.example", "raw-secret"] {
            assert!(!row.message.contains(hidden));
        }
        let shared = row.safe_line();
        assert!(shared.contains("Watch folder import"));
        for hidden in ["/private/watch", "private server name", "raw-secret"] {
            assert!(!shared.contains(hidden));
        }
    }

    #[test]
    fn missing_storage_and_rpc_failures_are_separate_checks() {
        let temp = tempfile::tempdir().unwrap();
        let storage = dir_check("Storage", "Watch folder", &temp.path().join("missing"));
        assert_eq!(storage.status, "Failure");
        let socket = connection_check(
            Some(&Profile::new("seedbox", "unix:///private/socket")),
            Some(&ConnectionState::Reconnecting {
                attempt: 1,
                retry_in: Duration::from_secs(1),
                error: "socket not found: /private/socket".into(),
            }),
        );
        assert_eq!(socket.status, "Failure");
        assert!(socket.evidence.contains("socket"));
        assert!(!socket.evidence.contains("/private/"));
        assert_eq!(hook_check(Some(1)).status, "Warning");
        assert_eq!(hook_check(None).status, "Unavailable");
    }
}
