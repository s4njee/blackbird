//! The client-side event log (E2.6). rtorrent keeps no per-torrent log reachable over RPC,
//! so Blackbird records transitions, messages and failed commands itself.

use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::path::PathBuf;

use crate::InfoHash;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Info,
    Warn,
    Error,
}

impl Level {
    pub fn label(self) -> &'static str {
        match self {
            Level::Info => "info",
            Level::Warn => "warn",
            Level::Error => "error",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Unix seconds.
    pub time: i64,
    pub level: Level,
    pub torrent: Option<InfoHash>,
    pub message: String,
}

/// Bounded logs: per torrent (default 200) and global (default 10,000).
#[derive(Debug)]
pub struct Log {
    per_torrent: HashMap<InfoHash, VecDeque<Entry>>,
    global: VecDeque<Entry>,
    per_torrent_cap: usize,
    global_cap: usize,
    file: Option<PathBuf>,
}

impl Default for Log {
    fn default() -> Self {
        Log::new(200, 10_000, None)
    }
}

impl Log {
    /// `file`: append every entry to this path too (off by default).
    pub fn new(per_torrent_cap: usize, global_cap: usize, file: Option<PathBuf>) -> Self {
        Log {
            per_torrent: HashMap::new(),
            global: VecDeque::new(),
            per_torrent_cap,
            global_cap,
            file,
        }
    }

    /// `$XDG_STATE_HOME/blackbird/desktop/events.log`.
    pub fn default_file() -> PathBuf {
        dirs::state_dir()
            .or_else(dirs::data_local_dir)
            .unwrap_or_else(|| PathBuf::from("."))
            .join(crate::legacy::NAME)
            .join("desktop")
            .join("events.log")
    }

    pub fn push(&mut self, entry: Entry) {
        if let Some(path) = &self.file {
            let line = format!(
                "{} {} {} {}\n",
                entry.time,
                entry.level.label(),
                entry
                    .torrent
                    .map(|h| h.to_string())
                    .unwrap_or_else(|| "-".into()),
                entry.message
            );
            let _ = std::fs::create_dir_all(path.parent().unwrap_or(path))
                .and_then(|_| {
                    std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(path)
                })
                .and_then(|mut f| f.write_all(line.as_bytes()));
        }
        if let Some(h) = entry.torrent {
            let q = self.per_torrent.entry(h).or_default();
            q.push_back(entry.clone());
            while q.len() > self.per_torrent_cap {
                q.pop_front();
            }
        }
        self.global.push_back(entry);
        while self.global.len() > self.global_cap {
            self.global.pop_front();
        }
    }

    pub fn torrent(&self, hash: &InfoHash) -> impl Iterator<Item = &Entry> {
        self.per_torrent.get(hash).into_iter().flatten()
    }

    pub fn global(&self) -> impl Iterator<Item = &Entry> {
        self.global.iter()
    }

    /// Forget a removed torrent's entries (they stay in the global log).
    pub fn forget(&mut self, hash: &InfoHash) {
        self.per_torrent.remove(hash);
    }
}

pub fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(t: Option<InfoHash>, i: i64) -> Entry {
        Entry {
            time: i,
            level: Level::Info,
            torrent: t,
            message: format!("m{i}"),
        }
    }

    #[test]
    fn caps_and_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("x/events.log");
        let mut log = Log::new(3, 5, Some(file.clone()));
        let a = InfoHash([1; 20]);
        for i in 0..10 {
            log.push(e(if i % 2 == 0 { Some(a) } else { None }, i));
        }
        assert_eq!(
            log.torrent(&a).map(|e| e.time).collect::<Vec<_>>(),
            vec![4, 6, 8]
        );
        assert_eq!(log.global().count(), 5);
        let text = std::fs::read_to_string(file).unwrap();
        assert_eq!(text.lines().count(), 10);
        log.forget(&a);
        assert_eq!(log.torrent(&a).count(), 0);
    }
}
