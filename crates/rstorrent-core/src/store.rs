//! The in-memory torrent store (plan §3.2, E2.1).
//!
//! Rows live in two parallel arrays indexed by a dense [`RowId`]: [`Hot`] holds the numbers
//! that change every poll and that sorting and aggregation read, [`Cold`] holds strings and
//! rarely-changing metadata. Applying a poll result returns a [`StoreDelta`] naming exactly
//! which rows and fields changed, and keeps [`Counts`] (the sidebar numbers and total rates)
//! up to date incrementally.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use crate::InfoHash;
use crate::rows::{SlimRow, StaticRow, SwarmRow, parse_scrape, tracker_host};
use crate::status::{self, Inputs, Status};

/// Shared immutable text; equal categories/hosts/directories share one allocation.
pub type Text = Arc<str>;

/// A row's stable index in the store while the torrent exists. Freed ids are reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RowId(pub u32);

impl RowId {
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

/// Which fields of a row changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Changed(pub u32);

impl Changed {
    pub const RATES: Changed = Changed(1 << 0);
    pub const PROGRESS: Changed = Changed(1 << 1);
    pub const STATUS: Changed = Changed(1 << 2);
    pub const NAME: Changed = Changed(1 << 3);
    pub const SIZE: Changed = Changed(1 << 4);
    pub const CATEGORY: Changed = Changed(1 << 5);
    pub const TRACKERS: Changed = Changed(1 << 6);
    pub const MESSAGE: Changed = Changed(1 << 7);
    pub const PEERS: Changed = Changed(1 << 8);
    pub const SWARM: Changed = Changed(1 << 9);
    pub const DATES: Changed = Changed(1 << 10);
    pub const QUEUE: Changed = Changed(1 << 11);
    pub const PATH: Changed = Changed(1 << 12);
    pub const FLAGS: Changed = Changed(1 << 13);
    pub const ETA: Changed = Changed(1 << 14);
    pub const RATIO: Changed = Changed(1 << 15);

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn contains(self, other: Changed) -> bool {
        self.0 & other.0 == other.0
    }

    pub fn intersects(self, other: Changed) -> bool {
        self.0 & other.0 != 0
    }
}

impl std::ops::BitOr for Changed {
    type Output = Changed;
    fn bitor(self, o: Changed) -> Changed {
        Changed(self.0 | o.0)
    }
}

impl std::ops::BitOrAssign for Changed {
    fn bitor_assign(&mut self, o: Changed) {
        self.0 |= o.0;
    }
}

/// Per-row flags in [`Hot::flags`].
pub mod flag {
    pub const STARTED: u16 = 1 << 0;
    pub const OPEN: u16 = 1 << 1;
    pub const ACTIVE: u16 = 1 << 2;
    /// Complete as best known: sticky while the torrent is closed (spike F5).
    pub const COMPLETE: u16 = 1 << 3;
    pub const HASHING: u16 = 1 << 4;
    pub const QUEUED: u16 = 1 << 5;
    pub const PAUSED_BY_US: u16 = 1 << 6;
    /// Paused, but not by rstorrent: maybe a failed start (spike F6).
    pub const EXTERNAL_PAUSE: u16 = 1 << 7;
    pub const MULTI_FILE: u16 = 1 << 8;
    pub const PRIVATE: u16 = 1 << 9;
    /// Static fields (name, size, trackers…) have been fetched.
    pub const HAS_STATIC: u16 = 1 << 10;
    /// Every enabled tracker failed its last announce.
    pub const TRACKERS_FAILING: u16 = 1 << 11;
    /// The view shows this optimistic state until the next poll confirms it (E2.4).
    pub const OPTIMISTIC: u16 = 1 << 12;
    /// Bypasses rstorrent's queue (`rstorrent.forced=1`, E10.3).
    pub const FORCED: u16 = 1 << 13;
}

/// Numbers read by sorting, filtering and aggregation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hot {
    pub down_rate: u64,
    pub up_rate: u64,
    pub completed: u64,
    pub size: u64,
    pub up_total: u64,
    /// Smoothed download rate for ETA (bytes/s).
    pub down_smoothed: f32,
    /// Seconds to completion, `None` when not downloading.
    pub eta_secs: Option<u32>,
    pub ratio_permille: u32,
    pub peers: u32,
    pub seeds: u32,
    /// Store-relative second when the download rate dropped to zero while downloading.
    pub zero_down_since: Option<u32>,
    pub status: Status,
    pub flags: u16,
}

impl Hot {
    fn new() -> Self {
        Hot {
            down_rate: 0,
            up_rate: 0,
            completed: 0,
            size: 0,
            up_total: 0,
            down_smoothed: 0.0,
            eta_secs: None,
            ratio_permille: 0,
            peers: 0,
            seeds: 0,
            zero_down_since: None,
            status: Status::Paused,
            flags: 0,
        }
    }

    pub fn has(&self, f: u16) -> bool {
        self.flags & f != 0
    }

    fn set(&mut self, f: u16, on: bool) {
        if on {
            self.flags |= f;
        } else {
            self.flags &= !f;
        }
    }

    pub fn progress(&self) -> f32 {
        if self.size == 0 {
            0.0
        } else {
            (self.completed as f64 / self.size as f64) as f32
        }
    }
}

/// Strings and slowly-changing metadata.
#[derive(Debug, Clone, PartialEq)]
pub struct Cold {
    pub hash: InfoHash,
    pub name: Text,
    pub category: Text,
    pub message: Text,
    pub directory: Text,
    pub trackers: Arc<[Text]>,
    /// Host of the first tracker, lower-cased ("" when trackerless).
    pub tracker_host: Text,
    /// `d.load_date`, or ruTorrent's `addtime` when that's set.
    pub added: i64,
    pub created: i64,
    pub started_at: i64,
    pub finished_at: i64,
    pub chunk_size: u32,
    pub size_chunks: u32,
    pub files: u32,
    pub priority: u8,
    pub queue_position: Option<u32>,
    pub swarm_seeds: Option<u32>,
    pub swarm_peers: Option<u32>,
    /// `d.throttle_name` ("" for none).
    pub throttle: Text,
}

/// Sidebar counts and totals, maintained incrementally.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Counts {
    pub total: u32,
    pub by_status: [u32; 8],
    pub by_category: HashMap<Text, u32>,
    pub by_tracker: HashMap<Text, u32>,
    pub down_rate: u64,
    pub up_rate: u64,
}

impl Counts {
    fn add(&mut self, h: &Hot, c: &Cold, sign: i64) {
        let bump = |n: &mut u32| *n = (*n as i64 + sign) as u32;
        bump(&mut self.total);
        bump(&mut self.by_status[h.status.index()]);
        for (map, key) in [
            (&mut self.by_category, &c.category),
            (&mut self.by_tracker, &c.tracker_host),
        ] {
            let e = map.entry(key.clone()).or_insert(0);
            bump(e);
            if *e == 0 {
                map.remove(key);
            }
        }
        self.down_rate = (self.down_rate as i64 + sign * h.down_rate as i64) as u64;
        self.up_rate = (self.up_rate as i64 + sign * h.up_rate as i64) as u64;
    }

    pub fn status(&self, s: Status) -> u32 {
        self.by_status[s.index()]
    }
}

/// What a poll result touched.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StoreDelta {
    pub added: Vec<RowId>,
    pub removed: Vec<(RowId, InfoHash)>,
    pub changed: Vec<(RowId, Changed)>,
    /// Status moves, `(row, from, to)`, for the event log.
    pub transitions: Vec<(RowId, Status, Status)>,
}

impl StoreDelta {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty() && self.changed.is_empty()
    }

    /// Fold `other` into `self` (e.g. several polls between two frames).
    pub fn merge(&mut self, other: StoreDelta) {
        let removed: HashSet<RowId> = other.removed.iter().map(|(id, _)| *id).collect();
        self.added.retain(|id| !removed.contains(id));
        self.changed.retain(|(id, _)| !removed.contains(id));
        self.added.extend(other.added);
        self.removed.extend(other.removed);
        self.transitions.retain(|(id, _, _)| !removed.contains(id));
        self.transitions.extend(other.transitions);
        let mut by_id: HashMap<RowId, usize> = self
            .changed
            .iter()
            .enumerate()
            .map(|(i, (id, _))| (*id, i))
            .collect();
        for (id, ch) in other.changed {
            match by_id.get(&id) {
                Some(&i) => self.changed[i].1 |= ch,
                None => {
                    by_id.insert(id, self.changed.len());
                    self.changed.push((id, ch));
                }
            }
        }
    }
}

/// Which torrents a slim poll covered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Every torrent (`main`): unknown hashes are added, missing ones removed.
    All,
    /// The `rstorrent_active` view: torrents that left it have stopped transferring.
    Active,
    /// An explicit set (visible rows, the selection): only those rows are touched.
    Subset,
}

/// Tunables for derivation.
#[derive(Debug, Clone, Copy)]
pub struct StoreConfig {
    pub stall_after_secs: u64,
    /// EMA weight of the newest sample for ETA smoothing.
    pub eta_alpha: f32,
}

impl Default for StoreConfig {
    fn default() -> Self {
        StoreConfig {
            stall_after_secs: status::STALL_AFTER_SECS,
            eta_alpha: 0.3,
        }
    }
}

pub struct Store {
    hot: Vec<Hot>,
    cold: Vec<Cold>,
    alive: Vec<bool>,
    free: Vec<u32>,
    index: HashMap<InfoHash, RowId>,
    intern: HashSet<Text>,
    counts: Counts,
    last_active: HashSet<RowId>,
    transitions: Vec<(RowId, Status, Status)>,
    epoch: Instant,
    pub config: StoreConfig,
}

impl Default for Store {
    fn default() -> Self {
        Self::new(StoreConfig::default())
    }
}

impl Store {
    pub fn new(config: StoreConfig) -> Self {
        Store {
            hot: Vec::new(),
            cold: Vec::new(),
            alive: Vec::new(),
            free: Vec::new(),
            index: HashMap::new(),
            intern: HashSet::new(),
            counts: Counts::default(),
            last_active: HashSet::new(),
            transitions: Vec::new(),
            epoch: Instant::now(),
            config,
        }
    }

    pub fn len(&self) -> usize {
        self.index.len()
    }

    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    pub fn id(&self, hash: &InfoHash) -> Option<RowId> {
        self.index.get(hash).copied()
    }

    pub fn hot(&self, id: RowId) -> &Hot {
        &self.hot[id.index()]
    }

    pub fn cold(&self, id: RowId) -> &Cold {
        &self.cold[id.index()]
    }

    pub fn is_alive(&self, id: RowId) -> bool {
        self.alive.get(id.index()).copied().unwrap_or(false)
    }

    /// Every live row id (unordered).
    pub fn ids(&self) -> impl Iterator<Item = RowId> + '_ {
        self.alive
            .iter()
            .enumerate()
            .filter(|(_, a)| **a)
            .map(|(i, _)| RowId(i as u32))
    }

    /// The whole hot array; dead slots are included, so pair with [`Store::is_alive`].
    pub fn hot_slice(&self) -> &[Hot] {
        &self.hot
    }

    pub fn counts(&self) -> &Counts {
        &self.counts
    }

    /// Hashes whose static fields haven't been fetched yet (for tier T3).
    pub fn needs_static(&self) -> Vec<InfoHash> {
        self.ids()
            .filter(|id| !self.hot(*id).has(flag::HAS_STATIC))
            .map(|id| self.cold(id).hash)
            .collect()
    }

    fn intern(&mut self, s: &str) -> Text {
        if let Some(t) = self.intern.get(s) {
            return t.clone();
        }
        let t: Text = Arc::from(s);
        self.intern.insert(t.clone());
        t
    }

    fn secs(&self, now: Instant) -> u32 {
        now.saturating_duration_since(self.epoch).as_secs() as u32
    }

    fn insert(&mut self, hash: InfoHash) -> RowId {
        let empty = self.intern("");
        let cold = Cold {
            hash,
            name: Arc::from(hash.to_string().as_str()),
            category: empty.clone(),
            message: empty.clone(),
            directory: empty.clone(),
            trackers: Arc::from(Vec::new()),
            tracker_host: empty.clone(),
            throttle: empty,
            added: 0,
            created: 0,
            started_at: 0,
            finished_at: 0,
            chunk_size: 0,
            size_chunks: 0,
            files: 0,
            priority: 2,
            queue_position: None,
            swarm_seeds: None,
            swarm_peers: None,
        };
        let id = match self.free.pop() {
            Some(i) => {
                self.hot[i as usize] = Hot::new();
                self.cold[i as usize] = cold;
                self.alive[i as usize] = true;
                RowId(i)
            }
            None => {
                self.hot.push(Hot::new());
                self.cold.push(cold);
                self.alive.push(true);
                RowId(self.hot.len() as u32 - 1)
            }
        };
        self.index.insert(hash, id);
        self.counts
            .add(&self.hot[id.index()], &self.cold[id.index()], 1);
        id
    }

    fn remove(&mut self, id: RowId) -> InfoHash {
        let hash = self.cold[id.index()].hash;
        self.counts
            .add(&self.hot[id.index()], &self.cold[id.index()], -1);
        self.index.remove(&hash);
        self.alive[id.index()] = false;
        self.last_active.remove(&id);
        self.free.push(id.0);
        hash
    }

    /// Run `f` on a row with counts kept consistent; returns what changed (adding
    /// [`Changed::STATUS`] when the derived status moved).
    fn update(
        &mut self,
        id: RowId,
        now: Instant,
        f: impl FnOnce(&mut Hot, &mut Cold, &mut Changed),
    ) -> Changed {
        let secs = self.secs(now);
        let config = self.config;
        let i = id.index();
        self.counts.add(&self.hot[i], &self.cold[i], -1);
        let before = self.hot[i].status;
        let mut ch = Changed::default();
        f(&mut self.hot[i], &mut self.cold[i], &mut ch);
        if !ch.is_empty() {
            ch |= derive(&mut self.hot[i], &self.cold[i], secs, config);
        }
        if self.hot[i].status != before {
            self.transitions.push((id, before, self.hot[i].status));
        }
        self.counts.add(&self.hot[i], &self.cold[i], 1);
        ch
    }

    /// Apply a slim poll (tiers T0–T2).
    pub fn apply_slim(&mut self, rows: Vec<SlimRow>, scope: Scope, now: Instant) -> StoreDelta {
        let mut delta = StoreDelta::default();
        let mut seen: HashSet<RowId> = HashSet::with_capacity(rows.len());
        for row in rows {
            let Ok(hash) = row.hash.parse::<InfoHash>() else {
                continue;
            };
            let id = match self.id(&hash) {
                Some(id) => id,
                None if scope == Scope::All => {
                    let id = self.insert(hash);
                    delta.added.push(id);
                    id
                }
                // The full poll will introduce it.
                None => continue,
            };
            seen.insert(id);
            let message = if self.cold[id.index()].message.as_ref() == row.message {
                None
            } else {
                Some(self.intern(&row.message))
            };
            let alpha = self.config.eta_alpha;
            let secs = self.secs(now);
            let ch = self.update(id, now, |h, c, ch| {
                apply_slim_row(h, c, ch, &row, message, alpha, secs)
            });
            if !ch.is_empty() && !delta.added.contains(&id) {
                delta.changed.push((id, ch));
            }
        }
        match scope {
            Scope::All => {
                let gone: Vec<RowId> = self.ids().filter(|id| !seen.contains(id)).collect();
                for id in gone {
                    let hash = self.remove(id);
                    delta.removed.push((id, hash));
                }
                self.last_active.retain(|id| seen.contains(id));
            }
            Scope::Active => {
                // Left the active view: no traffic and not hashing any more.
                let left: Vec<RowId> = self.last_active.difference(&seen).copied().collect();
                for id in left {
                    if !self.is_alive(id) {
                        continue;
                    }
                    let ch = self.update(id, now, |h, _, ch| {
                        if h.down_rate != 0 || h.up_rate != 0 {
                            h.down_rate = 0;
                            h.up_rate = 0;
                            *ch |= Changed::RATES;
                        }
                        if h.has(flag::HASHING) {
                            h.set(flag::HASHING, false);
                            *ch |= Changed::FLAGS;
                        }
                    });
                    if !ch.is_empty() {
                        delta.changed.push((id, ch));
                    }
                }
                self.last_active = seen;
            }
            Scope::Subset => {}
        }
        delta.transitions = std::mem::take(&mut self.transitions);
        delta
    }

    /// Apply tier T3 rows (names, sizes, paths, trackers…).
    pub fn apply_static(&mut self, rows: Vec<StaticRow>, now: Instant) -> StoreDelta {
        let mut delta = StoreDelta::default();
        for row in rows {
            let Some(id) = row.hash.parse::<InfoHash>().ok().and_then(|h| self.id(&h)) else {
                continue;
            };
            let category = self.intern(&row.category);
            let directory = self.intern(&row.directory);
            let throttle = self.intern(&row.throttle);
            let urls: Vec<Text> = row
                .tracker_urls
                .split_terminator('|')
                .map(|u| self.intern(u))
                .collect();
            let host = self.intern(
                &urls
                    .first()
                    .map(|u| tracker_host(u).to_ascii_lowercase())
                    .unwrap_or_default(),
            );
            let ch = self.update(id, now, |h, c, ch| {
                if *c.name != *row.name {
                    c.name = Arc::from(row.name.as_str());
                    *ch |= Changed::NAME;
                }
                if h.size != row.size_bytes {
                    h.size = row.size_bytes;
                    *ch |= Changed::SIZE | Changed::PROGRESS;
                }
                if c.category != category {
                    c.category = category;
                    *ch |= Changed::CATEGORY;
                }
                if c.directory != directory {
                    c.directory = directory;
                    *ch |= Changed::PATH;
                }
                if c.throttle != throttle {
                    c.throttle = throttle;
                    *ch |= Changed::FLAGS;
                }
                if *c.trackers != *urls {
                    c.trackers = Arc::from(urls);
                    *ch |= Changed::TRACKERS;
                }
                if c.tracker_host != host {
                    c.tracker_host = host;
                    *ch |= Changed::TRACKERS;
                }
                let added = row
                    .add_time
                    .trim()
                    .parse::<i64>()
                    .ok()
                    .filter(|t| *t > 0)
                    .unwrap_or(row.load_date);
                let dates = (added, row.creation_date, row.started_at, row.finished_at);
                if (c.added, c.created, c.started_at, c.finished_at) != dates {
                    (c.added, c.created, c.started_at, c.finished_at) = dates;
                    *ch |= Changed::DATES;
                }
                c.chunk_size = row.chunk_size.min(u32::MAX as u64) as u32;
                c.size_chunks = row.size_chunks.min(u32::MAX as u64) as u32;
                c.files = row.files.min(u32::MAX as u64) as u32;
                c.priority = row.priority.clamp(0, 3) as u8;
                let qpos = row.queue_position.trim().parse::<u32>().ok();
                if c.queue_position != qpos {
                    c.queue_position = qpos;
                    *ch |= Changed::QUEUE;
                }
                h.set(flag::MULTI_FILE, row.multi_file);
                h.set(flag::PRIVATE, row.private);
                // F5: a torrent that finished in this daemon's lifetime is complete even
                // while closed (and then reports 0 completed bytes).
                if row.finished_at > 0 && !h.has(flag::OPEN) && !h.has(flag::COMPLETE) {
                    h.set(flag::COMPLETE, true);
                    h.completed = h.size;
                    *ch |= Changed::PROGRESS;
                }
                if !h.has(flag::HAS_STATIC) {
                    h.set(flag::HAS_STATIC, true);
                    *ch |= Changed::FLAGS;
                }
            });
            if !ch.is_empty() {
                delta.changed.push((id, ch));
            }
        }
        delta.transitions = std::mem::take(&mut self.transitions);
        delta
    }

    /// Record a queue position rstorrent just wrote (E10).
    pub fn set_queue_position(&mut self, hash: &InfoHash, pos: u32, now: Instant) -> StoreDelta {
        let mut delta = StoreDelta::default();
        let Some(id) = self.id(hash) else {
            return delta;
        };
        let ch = self.update(id, now, |_, c, ch| {
            if c.queue_position != Some(pos) {
                c.queue_position = Some(pos);
                *ch |= Changed::QUEUE;
            }
        });
        if !ch.is_empty() {
            delta.changed.push((id, ch));
        }
        delta.transitions = std::mem::take(&mut self.transitions);
        delta
    }

    /// Record a torrent's throttle group (after rstorrent changed it).
    pub fn set_throttle(&mut self, hash: &InfoHash, name: &str, now: Instant) -> StoreDelta {
        let mut delta = StoreDelta::default();
        let Some(id) = self.id(hash) else {
            return delta;
        };
        let name = self.intern(name);
        let ch = self.update(id, now, |_, c, ch| {
            if c.throttle != name {
                c.throttle = name;
                *ch |= Changed::FLAGS;
            }
        });
        if !ch.is_empty() {
            delta.changed.push((id, ch));
        }
        delta.transitions = std::mem::take(&mut self.transitions);
        delta
    }

    /// Apply tier T4 rows (swarm sizes, tracker health).
    pub fn apply_swarm(&mut self, rows: Vec<SwarmRow>, now: Instant) -> StoreDelta {
        let mut delta = StoreDelta::default();
        for row in rows {
            let Some(id) = row.hash.parse::<InfoHash>().ok().and_then(|h| self.id(&h)) else {
                continue;
            };
            let scrapes = parse_scrape(&row.scrape);
            let enabled: Vec<_> = scrapes.iter().filter(|s| s.enabled).collect();
            let seeds = enabled.iter().map(|s| s.seeders).max();
            let peers = enabled.iter().map(|s| s.leechers).max();
            let failing = !enabled.is_empty() && enabled.iter().all(|s| s.failures > 0);
            let ch = self.update(id, now, |h, c, ch| {
                if (c.swarm_seeds, c.swarm_peers) != (seeds, peers) {
                    (c.swarm_seeds, c.swarm_peers) = (seeds, peers);
                    *ch |= Changed::SWARM;
                }
                if h.has(flag::TRACKERS_FAILING) != failing {
                    h.set(flag::TRACKERS_FAILING, failing);
                    *ch |= Changed::FLAGS;
                }
            });
            if !ch.is_empty() {
                delta.changed.push((id, ch));
            }
        }
        delta.transitions = std::mem::take(&mut self.transitions);
        delta
    }

    /// Show a state change before the daemon confirms it (E2.4). The next poll that covers
    /// the row overwrites it; [`Store::revert_optimistic`] undoes it on failure.
    pub fn set_optimistic(
        &mut self,
        id: RowId,
        started: bool,
        active: bool,
        now: Instant,
    ) -> Option<(Changed, Hot)> {
        if !self.is_alive(id) {
            return None;
        }
        let before = self.hot[id.index()];
        let ch = self.update(id, now, |h, _, ch| {
            h.set(flag::STARTED, started);
            h.set(flag::ACTIVE, active);
            if started {
                h.set(flag::OPEN, true);
            }
            if !active {
                h.down_rate = 0;
                h.up_rate = 0;
            }
            h.set(flag::OPTIMISTIC, true);
            *ch |= Changed::FLAGS | Changed::RATES;
        });
        Some((ch, before))
    }

    pub fn revert_optimistic(&mut self, id: RowId, before: Hot, now: Instant) -> Changed {
        if !self.is_alive(id) {
            return Changed::default();
        }
        self.update(id, now, |h, _, ch| {
            *h = before;
            *ch |= Changed::FLAGS | Changed::RATES;
        })
    }

    /// Recount from scratch; tests check it against the incremental [`Store::counts`].
    pub fn recount(&self) -> Counts {
        let mut c = Counts::default();
        for id in self.ids() {
            c.add(self.hot(id), self.cold(id), 1);
        }
        c
    }

    /// Recompute statuses that depend on time passing (stalled), e.g. once a second.
    pub fn tick(&mut self, now: Instant) -> StoreDelta {
        let secs = self.secs(now);
        let config = self.config;
        let mut delta = StoreDelta::default();
        let ids: Vec<RowId> = self
            .ids()
            .filter(|id| self.hot(*id).zero_down_since.is_some())
            .collect();
        for id in ids {
            let i = id.index();
            self.counts.add(&self.hot[i], &self.cold[i], -1);
            let before = self.hot[i].status;
            let ch = derive(&mut self.hot[i], &self.cold[i], secs, config);
            if self.hot[i].status != before {
                self.transitions.push((id, before, self.hot[i].status));
            }
            self.counts.add(&self.hot[i], &self.cold[i], 1);
            if !ch.is_empty() {
                delta.changed.push((id, ch));
            }
        }
        delta.transitions = std::mem::take(&mut self.transitions);
        delta
    }
}

fn apply_slim_row(
    h: &mut Hot,
    c: &mut Cold,
    ch: &mut Changed,
    row: &SlimRow,
    message: Option<Text>,
    alpha: f32,
    secs: u32,
) {
    let flags_before = h.flags;
    h.set(flag::OPTIMISTIC, false);
    h.set(flag::STARTED, row.state == 1);
    h.set(flag::OPEN, row.open);
    h.set(flag::ACTIVE, row.active);
    h.set(flag::HASHING, row.hashing != 0);
    h.set(flag::QUEUED, row.queued == "1");
    h.set(flag::PAUSED_BY_US, row.paused_by_us == "1");
    h.set(flag::FORCED, row.forced == "1");
    // F5: closed torrents report complete=0 and 0 bytes; keep what we last knew.
    if row.open {
        if h.has(flag::COMPLETE) != row.complete {
            h.set(flag::COMPLETE, row.complete);
        }
        if h.completed != row.completed_bytes {
            h.completed = row.completed_bytes;
            *ch |= Changed::PROGRESS;
        }
    }
    if h.flags != flags_before {
        *ch |= Changed::FLAGS;
    }
    if (h.down_rate, h.up_rate) != (row.down_rate, row.up_rate) {
        h.down_rate = row.down_rate;
        h.up_rate = row.up_rate;
        *ch |= Changed::RATES;
    }
    let peers = row.peers.clamp(0, u32::MAX as i64) as u32;
    let seeds = row.seeds.clamp(0, u32::MAX as i64) as u32;
    if (h.peers, h.seeds) != (peers, seeds) {
        (h.peers, h.seeds) = (peers, seeds);
        *ch |= Changed::PEERS;
    }
    if h.up_total != row.up_total {
        h.up_total = row.up_total;
        let ratio = if h.completed == 0 {
            0
        } else {
            (h.up_total as u128 * 1000 / h.completed as u128).min(u32::MAX as u128) as u32
        };
        if ratio != h.ratio_permille {
            h.ratio_permille = ratio;
            *ch |= Changed::RATIO;
        }
    }
    if let Some(m) = message {
        c.message = m;
        *ch |= Changed::MESSAGE;
    }
    // ETA from a smoothed rate.
    let downloading = h.has(flag::STARTED) && h.has(flag::ACTIVE) && !h.has(flag::COMPLETE);
    h.down_smoothed = if downloading {
        alpha * row.down_rate as f32 + (1.0 - alpha) * h.down_smoothed
    } else {
        0.0
    };
    let eta = (downloading && h.down_smoothed >= 1.0 && h.size > h.completed).then(|| {
        ((h.size - h.completed) as f64 / h.down_smoothed as f64).min(u32::MAX as f64) as u32
    });
    if eta != h.eta_secs {
        h.eta_secs = eta;
        *ch |= Changed::ETA;
    }
    // Stall tracking.
    let zero = downloading && row.down_rate == 0;
    match (zero, h.zero_down_since) {
        (true, None) => h.zero_down_since = Some(secs),
        (false, Some(_)) => h.zero_down_since = None,
        _ => {}
    }
}

/// Re-derive status and the external-pause flag; returns what changed.
fn derive(h: &mut Hot, c: &Cold, secs: u32, config: StoreConfig) -> Changed {
    let inputs = Inputs {
        started: h.has(flag::STARTED),
        open: h.has(flag::OPEN),
        active: h.has(flag::ACTIVE),
        complete: h.has(flag::COMPLETE),
        hashing: h.has(flag::HASHING),
        message: status::classify_message(&c.message),
        trackers_all_failing: h.has(flag::TRACKERS_FAILING) && h.peers == 0,
        queued: h.has(flag::QUEUED),
        zero_down_secs: h
            .zero_down_since
            .map_or(0, |s| secs.saturating_sub(s) as u64),
        has_metadata: h.size > 0,
    };
    let s = status::derive(&inputs, config.stall_after_secs);
    let ext = status::external_pause(s, &inputs, h.has(flag::PAUSED_BY_US));
    let mut ch = Changed::default();
    if s != h.status {
        h.status = s;
        ch |= Changed::STATUS;
    }
    if ext != h.has(flag::EXTERNAL_PAUSE) {
        h.set(flag::EXTERNAL_PAUSE, ext);
        ch |= Changed::FLAGS;
    }
    ch
}
