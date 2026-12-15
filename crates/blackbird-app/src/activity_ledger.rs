//! Durable desktop activity records. Each daemon profile has an isolated ledger.
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use blackbird_core::activity::{Bytes, Sample, TorrentSample};
use jiff::{Span, Timestamp, tz::TimeZone};
use serde::{Deserialize, Serialize};

const GAP: i64 = 120;
const HISTORY: usize = 10_000;
const GROUP_LIMIT: usize = 256;
const OTHER: &str = "\0other";

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Period {
    #[default]
    Day,
    Month,
    Year,
}

impl Period {
    pub const ALL: [Self; 3] = [Self::Day, Self::Month, Self::Year];
    pub fn title(self) -> &'static str {
        match self {
            Self::Day => "Day",
            Self::Month => "Month",
            Self::Year => "Year",
        }
    }
    pub fn format(self) -> &'static str {
        match self {
            Self::Day => "%Y-%m-%d",
            Self::Month => "%Y-%m",
            Self::Year => "%Y",
        }
    }
    fn width(self) -> usize {
        match self {
            Self::Day => 10,
            Self::Month => 7,
            Self::Year => 4,
        }
    }
    pub fn valid(self, s: &str) -> bool {
        s.is_empty()
            || s.len() == self.width()
                && jiff::civil::Date::strptime(
                    "%Y-%m-%d",
                    &match self {
                        Self::Day => s.to_owned(),
                        Self::Month => format!("{s}-01"),
                        Self::Year => format!("{s}-01-01"),
                    },
                )
                .is_ok()
    }
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Group {
    #[default]
    Total,
    Label,
    Tracker,
}

impl Group {
    pub const ALL: [Self; 3] = [Self::Total, Self::Label, Self::Tracker];
    pub fn title(self) -> &'static str {
        match self {
            Self::Total => "Daemon totals",
            Self::Label => "By label",
            Self::Tracker => "By tracker",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Self::Total => "total",
            Self::Label => "label",
            Self::Tracker => "tracker",
        }
    }
    pub fn name(self, key: &str) -> String {
        if key == OTHER {
            "Other (bucket limit)".into()
        } else if key.is_empty() {
            if self == Self::Tracker {
                "Unknown".into()
            } else {
                "Unlabeled".into()
            }
        } else {
            key.into()
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Kind {
    Added,
    Completed,
    Removed,
}

impl Kind {
    pub const ALL: [Self; 3] = [Self::Added, Self::Completed, Self::Removed];
    pub fn title(self) -> &'static str {
        match self {
            Self::Added => "Added",
            Self::Completed => "Completed",
            Self::Removed => "Removed",
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Activity {
    pub at: i64,
    pub kind: Kind,
    pub hash: String,
    pub name: String,
    pub label: String,
    pub tracker: String,
}

#[derive(Serialize, Deserialize, Default)]
struct Checkpoint {
    at: i64,
    process: String,
    bytes: Bytes,
}

impl Checkpoint {
    fn continuous(&self, now: i64, process: &str) -> bool {
        self.at > 0
            && !process.is_empty()
            && self.process == process
            && now > self.at
            && now.saturating_sub(self.at) <= GAP
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Bucket {
    global: Bytes,
    labels: BTreeMap<String, Bytes>,
    trackers: BTreeMap<String, Bytes>,
}

#[derive(Default, Serialize, Deserialize)]
struct State {
    since: i64,
    last: i64,
    global: Checkpoint,
    inventory: Checkpoint,
    torrents: BTreeMap<String, TorrentSample>,
    buckets: BTreeMap<String, Bucket>,
    events: Vec<Activity>,
}

#[derive(Serialize, Deserialize)]
struct Saved {
    version: u32,
    state: State,
}

pub(crate) struct Ledger {
    path: PathBuf,
    state: State,
    load_failed: bool,
    save_failed: bool,
}

#[derive(Default, Clone)]
pub(crate) struct Status {
    pub since: i64,
    pub updated: i64,
    pub problem: Option<&'static str>,
}

#[derive(Default, Clone)]
pub(crate) struct TrafficFilter {
    pub period: Period,
    pub group: Group,
    pub key: Option<String>,
    pub from: String,
    pub to: String,
}

#[derive(Default, Clone)]
pub(crate) struct TrafficReport {
    pub rows: Vec<(String, Bytes)>,
    pub groups: Vec<(String, Bytes)>,
    pub status: Status,
}

#[derive(Default, Clone)]
pub(crate) struct HistoryFilter {
    pub kind: Option<Kind>,
    pub label: Option<String>,
    pub tracker: Option<String>,
    pub search: String,
    pub offset: usize,
}

#[derive(Default, Clone)]
pub(crate) struct HistoryReport {
    pub rows: Vec<Activity>,
    pub labels: Vec<String>,
    pub trackers: Vec<String>,
    pub total: usize,
    pub status: Status,
}

impl Ledger {
    pub fn open(path: PathBuf) -> Self {
        let mut ledger = Self {
            path,
            state: State::default(),
            load_failed: false,
            save_failed: false,
        };
        match fs::read(&ledger.path) {
            Ok(bytes) => match serde_json::from_slice::<Saved>(&bytes) {
                Ok(saved) if saved.version == 1 => ledger.state = saved.state,
                _ => ledger.load_failed = true,
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(_) => ledger.load_failed = true,
        }
        ledger
    }

    pub fn record(&mut self, sample: Sample) {
        if self.load_failed
            || sample.at <= self.state.last
            || (sample.global.is_none() && sample.torrents.is_none())
        {
            return;
        }
        let at = sample.at;
        self.state.last = at;
        if self.state.since == 0 {
            self.state.since = at;
        }
        if let Some(global) = sample.global {
            let previous = &self.state.global;
            if previous.continuous(at, &sample.process) {
                let from = previous.at;
                let bytes = global.delta(previous.bytes);
                self.credit(from, at, bytes, None);
            }
            self.state.global = Checkpoint {
                at,
                process: sample.process.clone(),
                bytes: global,
            };
        }
        if let Some(torrents) = sample.torrents {
            let previous = &self.state.inventory;
            let from = previous.at;
            let same = !sample.process.is_empty() && previous.process == sample.process;
            let continuous = previous.continuous(at, &sample.process);
            let mut remaining = std::mem::take(&mut self.state.torrents);
            for mut item in torrents {
                if self.state.torrents.contains_key(&item.hash) {
                    continue;
                }
                let previous = remaining.remove(&item.hash);
                let reloaded = previous.as_ref().is_some_and(|p| {
                    same && p.loaded != 0 && item.loaded != 0 && p.loaded != item.loaded
                });
                match previous {
                    _ if from == 0 => item.finished = item.complete,
                    Some(prev) if !reloaded => {
                        item.finished = prev.finished || item.complete;
                        if !prev.finished && item.complete {
                            self.event(at, Kind::Completed, &item);
                        }
                        if continuous {
                            self.credit(from, at, item.counters.delta(prev.counters), Some(&item));
                        }
                    }
                    previous => {
                        if let Some(prev) = previous {
                            self.event(at, Kind::Removed, &prev);
                        }
                        self.event(at, Kind::Added, &item);
                        item.finished = item.complete;
                    }
                }
                self.state.torrents.insert(item.hash.clone(), item);
            }
            for (_, previous) in remaining {
                self.event(at, Kind::Removed, &previous);
            }
            self.state.inventory = Checkpoint {
                at,
                process: sample.process,
                bytes: Bytes::default(),
            };
        }
        self.prune(at);
        self.save_failed = self.save().is_err();
    }

    fn event(&mut self, at: i64, kind: Kind, item: &TorrentSample) {
        self.state.events.push(Activity {
            at,
            kind,
            hash: item.hash.clone(),
            name: item.name.clone(),
            label: item.label.clone(),
            tracker: item.tracker.clone(),
        });
    }

    fn credit(&mut self, from: i64, to: i64, bytes: Bytes, item: Option<&TorrentSample>) {
        if !bytes.any() {
            return;
        }
        let boundary = (from.div_euclid(86400) + 1) * 86400;
        if boundary < to {
            let (part, total) = ((boundary - from) as u64, (to - from) as u64);
            let share = |n: u64| n / total * part + n % total * part / total;
            let early = Bytes {
                down: share(bytes.down),
                up: share(bytes.up),
            };
            self.add(from, early, item);
            self.add(to - 1, bytes.delta(early), item);
        } else {
            self.add(to - 1, bytes, item);
        }
    }

    fn add(&mut self, at: i64, bytes: Bytes, item: Option<&TorrentSample>) {
        if !bytes.any() {
            return;
        }
        if let Ok(instant) = Timestamp::from_second(at) {
            let date = instant.to_zoned(TimeZone::UTC);
            for period in Period::ALL {
                let key = date.strftime(period.format()).to_string();
                let bucket = self.state.buckets.entry(key).or_default();
                if let Some(item) = item {
                    add_group(&mut bucket.labels, &item.label, bytes);
                    add_group(&mut bucket.trackers, &item.tracker, bytes);
                } else {
                    bucket.global = bucket.global.plus(bytes);
                }
            }
        }
    }

    fn prune(&mut self, at: i64) {
        let Ok(now) = Timestamp::from_second(at) else {
            return;
        };
        let local = now.to_zoned(TimeZone::UTC);
        let day = local
            .checked_sub(Span::new().days(399))
            .map(|d| d.strftime(Period::Day.format()).to_string())
            .unwrap_or_default();
        let month = local
            .checked_sub(Span::new().months(59))
            .map(|d| d.strftime(Period::Month.format()).to_string())
            .unwrap_or_default();
        let year = format!("{:04}", local.year() - 9);
        self.state.buckets.retain(|key, _| match key.len() {
            10 => key >= &day,
            7 => key >= &month,
            4 => key >= &year,
            _ => false,
        });
        let cutoff = local
            .checked_sub(Span::new().years(2))
            .map(|d| d.timestamp().as_second())
            .unwrap_or_default();
        let count = self
            .state
            .events
            .partition_point(|e| e.at < cutoff)
            .max(self.state.events.len().saturating_sub(HISTORY));
        self.state.events.drain(..count);
    }

    fn save(&self) -> io::Result<()> {
        #[derive(Serialize)]
        struct Borrowed<'a> {
            version: u32,
            state: &'a State,
        }
        let parent = self
            .path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        fs::create_dir_all(parent)?;
        let tmp = self.path.with_extension("json.tmp");
        let result = (|| {
            let file = OpenOptions::new()
                .create(true)
                .truncate(true)
                .write(true)
                .mode(0o600)
                .open(&tmp)?;
            let mut writer = BufWriter::new(file);
            serde_json::to_writer(
                &mut writer,
                &Borrowed {
                    version: 1,
                    state: &self.state,
                },
            )?;
            writer.flush()?;
            writer.get_ref().sync_all()?;
            fs::rename(&tmp, &self.path)?;
            File::open(parent)?.sync_all()
        })();
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        result
    }

    fn status(&self) -> Status {
        Status {
            since: self.state.since,
            updated: self.state.last,
            problem: if self.load_failed {
                Some("Existing activity could not be opened. It was not overwritten.")
            } else if self.save_failed {
                Some("Recent activity could not be saved. Check permissions and free space.")
            } else {
                None
            },
        }
    }

    pub fn traffic(&self, filter: &TrafficFilter) -> TrafficReport {
        let mut report = TrafficReport {
            status: self.status(),
            ..Default::default()
        };
        let mut groups: BTreeMap<String, Bytes> = BTreeMap::new();
        for (key, bucket) in self.state.buckets.iter().rev() {
            if key.len() != filter.period.width()
                || (!filter.from.is_empty() && key < &filter.from)
                || (!filter.to.is_empty() && key > &filter.to)
            {
                continue;
            }
            let mut bytes = Bytes::default();
            if filter.group == Group::Total {
                bytes = bucket.global;
            } else {
                let detail = if filter.group == Group::Label {
                    &bucket.labels
                } else {
                    &bucket.trackers
                };
                for (id, delta) in detail {
                    let total = groups.entry(id.clone()).or_default();
                    *total = total.plus(*delta);
                    if filter.key.as_ref().is_none_or(|k| k == id) {
                        bytes = bytes.plus(*delta);
                    }
                }
            }
            if bytes.any() {
                report.rows.push((key.clone(), bytes));
            }
        }
        report.groups = groups.into_iter().collect();
        report.groups.sort_by_key(|(key, bytes)| {
            (
                std::cmp::Reverse(bytes.down.saturating_add(bytes.up)),
                key.clone(),
            )
        });
        report
    }

    pub fn history(&self, filter: &HistoryFilter, limit: usize) -> HistoryReport {
        let mut report = HistoryReport {
            status: self.status(),
            ..Default::default()
        };
        let (mut labels, mut trackers) = (BTreeSet::new(), BTreeSet::new());
        let needle = filter.search.trim().to_lowercase();
        for item in self.state.events.iter().rev() {
            labels.insert(item.label.clone());
            trackers.insert(item.tracker.clone());
            if filter.kind.is_some_and(|k| k != item.kind)
                || filter.label.as_ref().is_some_and(|k| k != &item.label)
                || filter.tracker.as_ref().is_some_and(|k| k != &item.tracker)
                || (!needle.is_empty()
                    && !item.name.to_lowercase().contains(&needle)
                    && !item.hash.to_lowercase().contains(&needle))
            {
                continue;
            }
            if report.total >= filter.offset && report.rows.len() < limit {
                report.rows.push(item.clone());
            }
            report.total += 1;
        }
        report.labels = labels.into_iter().collect();
        report.trackers = trackers.into_iter().collect();
        report
    }

    pub fn export_traffic(&self, filter: &TrafficFilter) -> String {
        let mut out = String::from("period_utc,scope,group,downloaded_bytes,uploaded_bytes\r\n");
        let mut write = |period: &str, group: &str, bytes: Bytes| {
            if bytes.any() {
                out.push_str(&format!(
                    "{period},{},{},{},{}\r\n",
                    filter.group.key(),
                    csv(group),
                    bytes.down,
                    bytes.up
                ));
            }
        };
        for (key, bucket) in self.state.buckets.iter().rev() {
            if key.len() != filter.period.width()
                || (!filter.from.is_empty() && key < &filter.from)
                || (!filter.to.is_empty() && key > &filter.to)
            {
                continue;
            }
            if filter.group == Group::Total {
                write(key, "", bucket.global);
            } else {
                let groups = if filter.group == Group::Label {
                    &bucket.labels
                } else {
                    &bucket.trackers
                };
                for (id, bytes) in groups {
                    if filter.key.as_ref().is_none_or(|wanted| wanted == id) {
                        write(key, &filter.group.name(id), *bytes);
                    }
                }
            }
        }
        out
    }

    pub fn export_history(&self, filter: &HistoryFilter) -> String {
        let mut out = String::from("observed_at_utc,event,hash,name,label,tracker\r\n");
        let mut filter = filter.clone();
        filter.offset = 0;
        for item in self.history(&filter, HISTORY).rows {
            let date = Timestamp::from_second(item.at)
                .map(|t| t.to_string())
                .unwrap_or_default();
            out.push_str(&format!(
                "{date},{},{},{},{},{}\r\n",
                item.kind.title().to_ascii_lowercase(),
                item.hash,
                csv(&item.name),
                csv(&item.label),
                csv(&item.tracker)
            ));
        }
        out
    }
}

fn add_group(groups: &mut BTreeMap<String, Bytes>, key: &str, bytes: Bytes) {
    let key = if groups.len() >= GROUP_LIMIT - 1 && !groups.contains_key(key) {
        OTHER
    } else {
        key
    };
    let val = groups.entry(key.into()).or_default();
    *val = val.plus(bytes);
}

fn csv(raw: &str) -> String {
    let trimmed = raw.trim_start_matches([' ', '\r', '\n', '\t']);
    let prefix = if trimmed.starts_with(['=', '+', '-', '@']) || raw.starts_with(['\r', '\n', '\t'])
    {
        "'"
    } else {
        ""
    };
    format!("\"{prefix}{}\"", raw.replace('"', "\"\""))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at() -> i64 {
        "2026-12-05T23:59:30Z"
            .parse::<Timestamp>()
            .unwrap()
            .as_second()
    }

    fn row(label: &str, down: u64) -> TorrentSample {
        TorrentSample {
            hash: "0101010101010101010101010101010101010101".into(),
            name: "=episode".into(),
            label: label.into(),
            tracker: "tracker.example".into(),
            loaded: 1,
            complete: false,
            finished: false,
            counters: Bytes { down, up: 0 },
        }
    }

    #[test]
    fn reopens_checkpoints_and_keeps_global_and_attribution_separate() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("activity.json");
        let mut ledger = Ledger::open(path.clone());
        let now = at();
        let sample = |at, process: &str, down, rows| Sample {
            at,
            process: process.into(),
            global: Some(Bytes { down, up: 0 }),
            torrents: rows,
        };
        ledger.record(sample(now, "one", 100, Some(vec![row("old", 10)])));
        ledger.record(sample(now + 60, "one", 220, Some(vec![row("old", 30)])));
        let daily = ledger.traffic(&TrafficFilter::default());
        assert_eq!(
            daily.rows.iter().map(|(_, b)| b.down).collect::<Vec<_>>(),
            vec![60, 60]
        );
        let mut ledger = Ledger::open(path);
        ledger.record(sample(now + 90, "one", 240, Some(vec![row("new", 40)])));
        let report = ledger.traffic(&TrafficFilter {
            period: Period::Month,
            group: Group::Label,
            ..Default::default()
        });
        assert_eq!(
            report.groups,
            vec![
                ("old".into(), Bytes { down: 20, up: 0 }),
                ("new".into(), Bytes { down: 10, up: 0 })
            ]
        );
        ledger.record(sample(
            now + 110,
            "new daemon",
            8000,
            Some(vec![row("new", 500)]),
        ));
        ledger.record(sample(now + 400, "new daemon", 9000, None));
        ledger.record(sample(now + 430, "new daemon", 9050, None));
        let report = ledger.traffic(&TrafficFilter {
            period: Period::Year,
            ..Default::default()
        });
        assert_eq!(report.rows[0].1.down, 190);
        assert_eq!(ledger.history(&HistoryFilter::default(), 100).total, 0);
    }

    #[test]
    fn removal_retains_event_metadata_and_export_neutralizes_formula_cells() {
        let dir = tempfile::tempdir().unwrap();
        let mut ledger = Ledger::open(dir.path().join("activity.json"));
        let start = at();
        let set = |at, rows| Sample {
            at,
            process: "one".into(),
            global: None,
            torrents: Some(rows),
        };
        ledger.record(set(start, vec![]));
        ledger.record(set(start + 1, vec![row("first", 0)]));
        let mut finished = row("second", 20);
        finished.complete = true;
        ledger.record(set(start + 2, vec![finished]));
        ledger.record(set(start + 3, vec![]));
        let history = ledger.history(&HistoryFilter::default(), 100);
        assert_eq!(
            history.rows.iter().map(|r| r.kind).collect::<Vec<_>>(),
            vec![Kind::Removed, Kind::Completed, Kind::Added]
        );
        assert_eq!(history.rows[0].label, "second");
        assert_eq!(history.rows[2].label, "first");
        assert!(
            ledger
                .export_history(&HistoryFilter::default())
                .contains("\"'=episode\"")
        );
    }
}
