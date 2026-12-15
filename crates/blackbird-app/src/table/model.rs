//! The torrent table's view model (plan E4.1–E4.3): display order, cached cell text,
//! sorting and selection. No GPUI types beyond `SharedString`, so it is unit-tested.
//!
//! Display strings are rebuilt only for rows a [`StoreDelta`] touches. Sorting is a full
//! stable sort when the key changes or many rows moved, and binary re-insertion otherwise.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use blackbird_core::format;
use blackbird_core::store::{Changed, Cold, Hot, RowId, Store, StoreDelta, flag};
use blackbird_core::{InfoHash, Status};
use gpui::SharedString;

use super::columns::ColumnId;
use super::filter::{Compiled, Filter, SearchKeys, StatusFilter};
use crate::state::SortState;

/// Re-place rows one by one up to this many moved rows; beyond it, re-sort everything.
const INCREMENTAL_LIMIT: usize = 64;

/// Everything one row needs to paint, so rendering never touches the store.
#[derive(Debug, Clone, PartialEq)]
pub struct RowView {
    pub hash: InfoHash,
    pub name: SharedString,
    name_key: Arc<str>,
    pub queue: SharedString,
    pub size: SharedString,
    pub progress: f32,
    pub progress_text: SharedString,
    pub status: Status,
    /// Paused, but not by Blackbird (spike F6): the UI shows a hint.
    pub external_pause: bool,
    /// The Status cell: the status, "Paused*" for an external pause, "Fetching metadata"
    /// for a magnet that has none yet (E6.2).
    pub status_text: SharedString,
    pub seeds: SharedString,
    pub peers: SharedString,
    pub down: SharedString,
    pub up: SharedString,
    pub down_active: bool,
    pub up_active: bool,
    pub eta: SharedString,
    pub ratio: SharedString,
    pub tracker: SharedString,
    pub added: SharedString,
    pub downloaded: SharedString,
    pub uploaded: SharedString,
    pub remaining: SharedString,
    pub save_path: SharedString,
    pub category: SharedString,
    pub completed_on: SharedString,
    pub info_hash: SharedString,
    /// "↓ 300 KiB/s ↑ 40 KiB/s" for torrents in a Blackbird throttle group.
    pub limits: SharedString,
    pub message: SharedString,
    pub keys: SearchKeys,
}

impl RowView {
    pub fn build(h: &Hot, c: &Cold) -> Self {
        Self::build_with(h, c, true)
    }

    pub fn build_with(h: &Hot, c: &Cold, collapse_trackers: bool) -> Self {
        let seeding = h.status == Status::Seeding;
        let external_pause = h.has(flag::EXTERNAL_PAUSE);
        let status_text: SharedString = match h.status {
            // Force-started torrents bypass the queue (E10.3).
            s if h.has(flag::FORCED)
                && matches!(s, Status::Downloading | Status::Seeding | Status::Stalled) =>
            {
                format!("[F] {}", s.label()).into()
            }
            Status::Paused if external_pause => "Paused*".into(),
            Status::Downloading if h.size == 0 => "Fetching metadata".into(),
            s => s.label().into(),
        };
        let remaining = h.size.saturating_sub(h.completed);
        RowView {
            hash: c.hash,
            name: c.name.to_string().into(),
            name_key: Arc::from(c.name.to_lowercase()),
            queue: c
                .queue_position
                .map(|q| q.to_string().into())
                .unwrap_or_default(),
            size: if h.size == 0 {
                "?".into()
            } else {
                format::bytes(h.size).into()
            },
            progress: h.progress(),
            progress_text: format::percent(h.progress()).into(),
            status: h.status,
            external_pause,
            status_text,
            seeds: format::peers(h.seeds, c.swarm_seeds).into(),
            peers: format::peers(h.peers.saturating_sub(h.seeds), c.swarm_peers).into(),
            down: format::rate(h.down_rate).into(),
            up: format::rate(h.up_rate).into(),
            down_active: h.down_rate > 0,
            up_active: h.up_rate > 0,
            eta: format::eta(h.eta_secs, seeding).into(),
            ratio: format::ratio(h.ratio_permille).into(),
            tracker: c.tracker_host.to_string().into(),
            added: format::short_date(c.added).into(),
            downloaded: format::bytes(h.completed).into(),
            uploaded: format::bytes(h.up_total).into(),
            remaining: format::bytes(remaining).into(),
            save_path: c.directory.to_string().into(),
            category: c.category.to_string().into(),
            completed_on: format::long_date(c.finished_at).into(),
            info_hash: c.hash.to_string().into(),
            limits: limits_text(&c.throttle).into(),
            message: c.message.to_string().into(),
            keys: SearchKeys::build(c, collapse_trackers),
        }
    }

    /// The text shown in `col` (Progress and Status paint more than text).
    pub fn text(&self, col: ColumnId) -> SharedString {
        match col {
            ColumnId::Queue => self.queue.clone(),
            ColumnId::Name => self.name.clone(),
            ColumnId::Size => self.size.clone(),
            ColumnId::Progress => self.progress_text.clone(),
            ColumnId::Status => self.status_text.clone(),
            ColumnId::Seeds => self.seeds.clone(),
            ColumnId::Peers => self.peers.clone(),
            ColumnId::Down => self.down.clone(),
            ColumnId::Up => self.up.clone(),
            ColumnId::Eta => self.eta.clone(),
            ColumnId::Ratio => self.ratio.clone(),
            ColumnId::Tracker => self.tracker.clone(),
            ColumnId::Added => self.added.clone(),
            ColumnId::Downloaded => self.downloaded.clone(),
            ColumnId::Uploaded => self.uploaded.clone(),
            ColumnId::Remaining => self.remaining.clone(),
            ColumnId::SavePath => self.save_path.clone(),
            ColumnId::Category => self.category.clone(),
            ColumnId::CompletedOn => self.completed_on.clone(),
            ColumnId::InfoHash => self.info_hash.clone(),
            ColumnId::Limits => self.limits.clone(),
        }
    }
}

/// Which store changes can move a row when sorted by `col`.
pub fn sort_sensitivity(col: ColumnId) -> Changed {
    match col {
        ColumnId::Queue => Changed::QUEUE,
        ColumnId::Name => Changed::NAME,
        ColumnId::Size => Changed::SIZE,
        ColumnId::Progress | ColumnId::Remaining => Changed::PROGRESS | Changed::SIZE,
        ColumnId::Status => Changed::STATUS,
        ColumnId::Seeds | ColumnId::Peers => Changed::PEERS | Changed::SWARM,
        ColumnId::Down | ColumnId::Up => Changed::RATES,
        ColumnId::Eta => Changed::ETA,
        ColumnId::Ratio | ColumnId::Uploaded => Changed::RATIO | Changed::RATES,
        ColumnId::Tracker => Changed::TRACKERS,
        ColumnId::Added | ColumnId::CompletedOn => Changed::DATES,
        ColumnId::Downloaded => Changed::PROGRESS,
        ColumnId::SavePath => Changed::PATH,
        ColumnId::Category => Changed::CATEGORY,
        ColumnId::InfoHash => Changed::default(),
        ColumnId::Limits => Changed::FLAGS,
    }
}

/// The Limits column for a throttle group name.
fn limits_text(throttle: &str) -> String {
    let cap = |kib: u64| {
        if kib == 0 {
            "∞".to_owned()
        } else {
            blackbird_core::format::rate(kib * 1024)
        }
    };
    match blackbird_core::engine::parse_throttle_group(throttle) {
        Some((d, u)) => format!("↓ {} ↑ {}", cap(d), cap(u)),
        None if throttle.is_empty() => String::new(),
        // A group set up outside rstorrent.
        None => throttle.to_owned(),
    }
}

/// Selection is held by info-hash, so it survives sorting, filtering and refreshes (E4.3).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Selection {
    set: HashSet<InfoHash>,
    anchor: Option<InfoHash>,
    focus: Option<InfoHash>,
}

impl Selection {
    pub fn contains(&self, h: &InfoHash) -> bool {
        self.set.contains(h)
    }

    pub fn len(&self) -> usize {
        self.set.len()
    }

    pub fn is_empty(&self) -> bool {
        self.set.is_empty()
    }

    pub fn focus(&self) -> Option<InfoHash> {
        self.focus
    }

    pub fn iter(&self) -> impl Iterator<Item = &InfoHash> {
        self.set.iter()
    }

    pub fn hashes(&self) -> Vec<InfoHash> {
        self.set.iter().copied().collect()
    }
}

/// Sidebar counts. Faceted: each section counts rows matching the *other* sections'
/// filters and the search (E5.4).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Facets {
    /// Rows matching everything except the status filter ("All").
    pub all: u32,
    pub status: HashMap<StatusFilter, u32>,
    /// Sorted by name.
    pub categories: Vec<(String, u32)>,
    /// Sorted by count, then name.
    pub trackers: Vec<(String, u32)>,
    /// Torrents whose trackers all fail.
    pub failing: u32,
}

#[derive(Default)]
pub struct TableModel {
    /// Every row, sorted.
    sorted: Vec<RowId>,
    /// RowId → index in `sorted`.
    sorted_pos: Vec<u32>,
    filter: Filter,
    compiled: Compiled,
    facets: Facets,
    /// Count each section against the others' filters; off counts raw totals (E5.4).
    pub faceted: bool,
    /// Group trackers by registrable domain (E5.3).
    pub collapse_trackers: bool,
    /// Rows shown: `sorted` filtered.
    order: Vec<RowId>,
    views: Vec<Option<RowView>>,
    /// RowId → index in `order` (`u32::MAX` when not shown).
    position: Vec<u32>,
    sort: SortState,
    pub selection: Selection,
    /// Hold row order still (pointer over the table, E4.2); re-sort when released.
    frozen: bool,
    resort_pending: bool,
}

impl TableModel {
    pub fn new(sort: SortState) -> Self {
        TableModel {
            sort,
            faceted: true,
            collapse_trackers: true,
            ..Default::default()
        }
    }

    pub fn filter(&self) -> &Filter {
        &self.filter
    }

    pub fn facets(&self) -> &Facets {
        &self.facets
    }

    /// Change the filter and recompute the shown rows (no re-sort needed).
    pub fn set_filter(&mut self, store: &Store, filter: Filter) {
        self.compiled = Compiled::new(&filter);
        self.filter = filter;
        self.refilter(store);
    }

    /// Selected rows that are currently shown: what actions apply to.
    pub fn selected_visible(&self, store: &Store) -> Vec<InfoHash> {
        self.selection
            .set
            .iter()
            .copied()
            .filter(|h| self.index_of(store, h).is_some())
            .collect()
    }

    pub fn len(&self) -> usize {
        self.order.len()
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    pub fn sort(&self) -> SortState {
        self.sort
    }

    /// The row painted at display index `i`.
    pub fn row(&self, i: usize) -> Option<&RowView> {
        self.order
            .get(i)
            .and_then(|id| self.views[id.index()].as_ref())
    }

    pub fn index_of(&self, store: &Store, hash: &InfoHash) -> Option<usize> {
        let id = store.id(hash)?;
        self.position
            .get(id.index())
            .copied()
            .filter(|p| *p != u32::MAX)
            .map(|p| p as usize)
    }

    fn view(&self, id: RowId) -> &RowView {
        self.views[id.index()]
            .as_ref()
            .expect("shown rows have views")
    }

    fn ensure_capacity(&mut self, id: RowId) {
        if self.views.len() <= id.index() {
            self.views.resize(id.index() + 1, None);
            self.position.resize(id.index() + 1, u32::MAX);
            self.sorted_pos.resize(id.index() + 1, u32::MAX);
        }
    }

    /// Rebuild everything from the store (first load, reconnect).
    pub fn rebuild(&mut self, store: &Store) {
        self.sorted.clear();
        self.views.clear();
        self.position.clear();
        self.sorted_pos.clear();
        for id in store.ids() {
            self.ensure_capacity(id);
            self.views[id.index()] = Some(RowView::build_with(
                store.hot(id),
                store.cold(id),
                self.collapse_trackers,
            ));
            self.sorted.push(id);
        }
        self.sort_all(store);
        self.prune_selection(store);
    }

    /// Apply a store delta; returns whether anything visible changed.
    pub fn apply(&mut self, store: &Store, delta: &StoreDelta) -> bool {
        if delta.is_empty() {
            return false;
        }
        let removed: HashSet<RowId> = delta.removed.iter().map(|(id, _)| *id).collect();
        let mut focus_index = None;
        if !removed.is_empty() {
            if let Some(f) = self.selection.focus
                && let Some((id, _)) = delta.removed.iter().find(|(_, h)| *h == f)
            {
                focus_index = self
                    .position
                    .get(id.index())
                    .copied()
                    .filter(|p| *p != u32::MAX);
            }
            self.sorted.retain(|id| !removed.contains(id));
            for (id, hash) in &delta.removed {
                if let Some(v) = self.views.get_mut(id.index()) {
                    *v = None;
                }
                self.selection.set.remove(hash);
                if self.selection.anchor == Some(*hash) {
                    self.selection.anchor = None;
                }
            }
        }
        let sensitivity = sort_sensitivity(self.sort.column) | Changed::NAME;
        let mut moved: Vec<RowId> = Vec::new();
        for (id, ch) in &delta.changed {
            if removed.contains(id) || !store.is_alive(*id) {
                continue;
            }
            self.ensure_capacity(*id);
            self.views[id.index()] = Some(RowView::build_with(
                store.hot(*id),
                store.cold(*id),
                self.collapse_trackers,
            ));
            if ch.intersects(sensitivity) {
                moved.push(*id);
            }
        }
        let mut added = Vec::new();
        for id in &delta.added {
            if !store.is_alive(*id) {
                continue;
            }
            self.ensure_capacity(*id);
            self.views[id.index()] = Some(RowView::build_with(
                store.hot(*id),
                store.cold(*id),
                self.collapse_trackers,
            ));
            added.push(*id);
        }
        let structural = !added.is_empty() || !removed.is_empty();
        if structural || moved.len() > INCREMENTAL_LIMIT {
            self.sorted.extend(added.iter().copied());
            self.sort_sorted(store);
        } else {
            for id in moved {
                self.reposition(store, id);
            }
        }
        if self.frozen {
            // Hold the shown order: drop removed rows, append new matches, refresh facets.
            self.order.retain(|id| !removed.contains(id));
            for id in &added {
                if self.shows(store, *id) {
                    self.order.push(*id);
                }
            }
            self.reindex();
            self.compute_facets(store);
            self.resort_pending = true;
        } else {
            self.refilter(store);
        }
        if let Some(i) = focus_index {
            // E6.5: after removal, focus moves to the row now at the same index.
            let i = (i as usize).min(self.order.len().saturating_sub(1));
            let next = self.order.get(i).map(|id| self.view(*id).hash);
            self.selection.focus = next;
            if let Some(h) = next
                && self.selection.set.is_empty()
            {
                self.selection.set.insert(h);
                self.selection.anchor = Some(h);
            }
        }
        true
    }

    fn shows(&self, store: &Store, id: RowId) -> bool {
        self.compiled
            .matches(store.hot(id), store.cold(id), &self.view(id).keys)
    }

    /// Recompute the shown rows from `sorted` and the sidebar counts, in one pass.
    fn refilter(&mut self, store: &Store) {
        let mut order = std::mem::take(&mut self.order);
        order.clear();
        let mut f = Facets::default();
        let mut cats: HashMap<String, u32> = HashMap::new();
        let mut trs: HashMap<String, u32> = HashMap::new();
        let c = &self.compiled;
        for &id in &self.sorted {
            let (h, cold, k) = (store.hot(id), store.cold(id), &self.view(id).keys);
            let (s_ok, c_ok, t_ok, q_ok) = (
                c.status_ok(h),
                c.category_ok(cold),
                c.tracker_ok(h, k),
                c.query_ok(k),
            );
            if s_ok && c_ok && t_ok && q_ok {
                order.push(id);
            }
            let faceted = self.faceted;
            if !faceted || (c_ok && t_ok && q_ok) {
                f.all += 1;
                for sf in StatusFilter::ALL {
                    if sf.matches(h) {
                        *f.status.entry(sf).or_default() += 1;
                    }
                }
            }
            if !faceted || (s_ok && t_ok && q_ok) {
                *cats.entry(cold.category.to_string()).or_default() += 1;
            }
            if !faceted || (s_ok && c_ok && q_ok) {
                *trs.entry(k.group.clone()).or_default() += 1;
                if h.has(blackbird_core::store::flag::TRACKERS_FAILING) {
                    f.failing += 1;
                }
            }
        }
        f.categories = cats.into_iter().collect();
        f.categories.sort();
        f.trackers = trs.into_iter().collect();
        f.trackers
            .sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        self.facets = f;
        self.order = order;
        self.reindex();
    }

    fn compute_facets(&mut self, store: &Store) {
        let order = self.order.clone();
        self.refilter(store);
        self.order = order;
        self.reindex();
    }

    pub fn set_sort(&mut self, store: &Store, sort: SortState) {
        self.sort = sort;
        self.sort_all(store);
    }

    /// Click a header: sort by `col`, or flip direction if it already is.
    pub fn toggle_sort(&mut self, store: &Store, col: ColumnId) -> SortState {
        let sort = if self.sort.column == col {
            SortState {
                column: col,
                descending: !self.sort.descending,
            }
        } else {
            // Numbers read best biggest-first; text and dates A→Z / oldest-first.
            let descending = matches!(
                col,
                ColumnId::Size
                    | ColumnId::Progress
                    | ColumnId::Down
                    | ColumnId::Up
                    | ColumnId::Ratio
                    | ColumnId::Seeds
                    | ColumnId::Peers
                    | ColumnId::Downloaded
                    | ColumnId::Uploaded
                    | ColumnId::Remaining
            );
            SortState {
                column: col,
                descending,
            }
        };
        self.set_sort(store, sort);
        sort
    }

    pub fn set_frozen(&mut self, store: &Store, frozen: bool) {
        self.frozen = frozen;
        if !frozen && self.resort_pending {
            self.resort_pending = false;
            self.refilter(store);
        }
    }

    fn compare(&self, store: &Store, a: RowId, b: RowId) -> Ordering {
        let (ha, hb) = (store.hot(a), store.hot(b));
        let (ca, cb) = (store.cold(a), store.cold(b));
        let (va, vb) = (self.view(a), self.view(b));
        let primary = match self.sort.column {
            ColumnId::Queue => ca
                .queue_position
                .unwrap_or(u32::MAX)
                .cmp(&cb.queue_position.unwrap_or(u32::MAX)),
            ColumnId::Name => Ordering::Equal,
            ColumnId::Size => ha.size.cmp(&hb.size),
            ColumnId::Progress => ha.progress().total_cmp(&hb.progress()),
            ColumnId::Status => ha.status.cmp(&hb.status),
            ColumnId::Seeds => (ha.seeds, ca.swarm_seeds).cmp(&(hb.seeds, cb.swarm_seeds)),
            ColumnId::Peers => (ha.peers, ca.swarm_peers).cmp(&(hb.peers, cb.swarm_peers)),
            ColumnId::Down => ha.down_rate.cmp(&hb.down_rate),
            ColumnId::Up => ha.up_rate.cmp(&hb.up_rate),
            ColumnId::Eta => ha
                .eta_secs
                .unwrap_or(u32::MAX)
                .cmp(&hb.eta_secs.unwrap_or(u32::MAX)),
            ColumnId::Ratio => ha.ratio_permille.cmp(&hb.ratio_permille),
            ColumnId::Tracker => ca.tracker_host.cmp(&cb.tracker_host),
            ColumnId::Added => ca.added.cmp(&cb.added),
            ColumnId::Downloaded => ha.completed.cmp(&hb.completed),
            ColumnId::Uploaded => ha.up_total.cmp(&hb.up_total),
            ColumnId::Remaining => ha
                .size
                .saturating_sub(ha.completed)
                .cmp(&hb.size.saturating_sub(hb.completed)),
            ColumnId::SavePath => ca.directory.cmp(&cb.directory),
            ColumnId::Category => ca.category.cmp(&cb.category),
            ColumnId::CompletedOn => ca.finished_at.cmp(&cb.finished_at),
            ColumnId::InfoHash => ca.hash.cmp(&cb.hash),
            ColumnId::Limits => ca.throttle.cmp(&cb.throttle),
        };
        let primary = if self.sort.descending {
            primary.reverse()
        } else {
            primary
        };
        // Name is the stable tie-breaker (and follows the direction when sorting by name).
        primary.then_with(|| {
            let n = va
                .name_key
                .cmp(&vb.name_key)
                .then_with(|| ca.hash.cmp(&cb.hash));
            if self.sort.column == ColumnId::Name && self.sort.descending {
                n.reverse()
            } else {
                n
            }
        })
    }

    fn sort_all(&mut self, store: &Store) {
        self.sort_sorted(store);
        self.refilter(store);
    }

    fn sort_sorted(&mut self, store: &Store) {
        let mut sorted = std::mem::take(&mut self.sorted);
        sorted.sort_by(|a, b| self.compare(store, *a, *b));
        self.sorted = sorted;
        self.reindex_sorted();
    }

    fn reindex_sorted(&mut self) {
        for p in self.sorted_pos.iter_mut() {
            *p = u32::MAX;
        }
        for (i, id) in self.sorted.iter().enumerate() {
            self.sorted_pos[id.index()] = i as u32;
        }
    }

    fn reposition(&mut self, store: &Store, id: RowId) {
        let Some(&p) = self.sorted_pos.get(id.index()) else {
            return;
        };
        if p == u32::MAX {
            return;
        }
        self.sorted.remove(p as usize);
        let at = self
            .sorted
            .partition_point(|x| self.compare(store, *x, id) == Ordering::Less);
        self.sorted.insert(at, id);
        let (lo, hi) = (at.min(p as usize), at.max(p as usize));
        for i in lo..=hi.min(self.sorted.len() - 1) {
            self.sorted_pos[self.sorted[i].index()] = i as u32;
        }
    }

    fn reindex(&mut self) {
        for p in self.position.iter_mut() {
            *p = u32::MAX;
        }
        for (i, id) in self.order.iter().enumerate() {
            self.position[id.index()] = i as u32;
        }
    }

    fn prune_selection(&mut self, store: &Store) {
        self.selection.set.retain(|h| store.id(h).is_some());
        if self.selection.focus.is_some_and(|f| store.id(&f).is_none()) {
            self.selection.focus = None;
        }
    }

    fn hash_at(&self, i: usize) -> Option<InfoHash> {
        self.row(i).map(|r| r.hash)
    }

    pub fn focus_index(&self, store: &Store) -> Option<usize> {
        self.selection.focus.and_then(|h| self.index_of(store, &h))
    }

    /// After removing the selection: select the first row below it that stays, else the
    /// nearest one above (E6.5).
    pub fn select_after_removal(&mut self, store: &Store, removed: &[InfoHash]) -> Option<usize> {
        let gone: HashSet<InfoHash> = removed.iter().copied().collect();
        let last = removed
            .iter()
            .filter_map(|h| self.index_of(store, h))
            .max()?;
        let keep = |k: &usize| self.hash_at(*k).is_some_and(|h| !gone.contains(&h));
        let next = (last + 1..self.order.len())
            .find(keep)
            .or_else(|| (0..last).rev().find(keep));
        match next {
            Some(i) => self.click(i),
            None => self.clear_selection(),
        }
        next
    }

    /// Plain click: select only this row.
    pub fn click(&mut self, i: usize) {
        if let Some(h) = self.hash_at(i) {
            self.selection.set.clear();
            self.selection.set.insert(h);
            self.selection.anchor = Some(h);
            self.selection.focus = Some(h);
        }
    }

    /// Ctrl/Cmd-click: toggle this row.
    pub fn toggle(&mut self, i: usize) {
        if let Some(h) = self.hash_at(i) {
            if self.selection.set.remove(&h) {
                if self.selection.is_empty() {
                    self.clear_selection();
                    return;
                }
            } else {
                self.selection.set.insert(h);
            }
            self.selection.anchor = Some(h);
            self.selection.focus = Some(h);
        }
    }

    /// Shift-click: select from the anchor to this row.
    pub fn extend_to(&mut self, store: &Store, i: usize) {
        let anchor = self
            .selection
            .anchor
            .and_then(|a| self.index_of(store, &a))
            .unwrap_or(i);
        let (lo, hi) = (anchor.min(i), anchor.max(i));
        self.selection.set = (lo..=hi).filter_map(|k| self.hash_at(k)).collect();
        self.selection.focus = self.hash_at(i);
        if self.selection.anchor.is_none() {
            self.selection.anchor = self.hash_at(anchor);
        }
    }

    pub fn select_all(&mut self) {
        self.selection.set = (0..self.order.len())
            .filter_map(|k| self.hash_at(k))
            .collect();
    }

    pub fn clear_selection(&mut self) {
        self.selection = Selection::default();
    }

    /// Arrow keys / PgUp / PgDn / Home / End; `extend` holds Shift. Returns the new index.
    pub fn move_focus(&mut self, store: &Store, delta: isize, extend: bool) -> Option<usize> {
        if self.order.is_empty() {
            return None;
        }
        let last = self.order.len() as isize - 1;
        let to = match self.focus_index(store) {
            Some(i) => (i as isize + delta).clamp(0, last) as usize,
            None if delta < 0 => last as usize,
            None => 0,
        };
        if extend {
            self.extend_to(store, to);
        } else {
            self.click(to);
        }
        Some(to)
    }

    /// Display order as hashes, for publishing visible rows to the engine.
    pub fn hashes(&self, range: std::ops::Range<usize>) -> Vec<InfoHash> {
        range.filter_map(|i| self.hash_at(i)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use blackbird_core::rows::{SlimRow, StaticRow};
    use blackbird_core::store::Scope;
    use std::time::Instant;

    fn hash(i: usize) -> String {
        format!("{i:040X}")
    }

    fn store(n: usize) -> Store {
        let mut s = Store::default();
        let now = Instant::now();
        let slim = (0..n)
            .map(|i| SlimRow {
                hash: hash(i),
                state: 1,
                open: true,
                active: i % 3 != 0,
                down_rate: (i as u64 * 37) % 1000,
                completed_bytes: i as u64 * 10,
                ..Default::default()
            })
            .collect();
        s.apply_slim(slim, Scope::All, now);
        let stat = (0..n)
            .map(|i| StaticRow {
                hash: hash(i),
                name: format!("Torrent {:03}", (i * 7) % n),
                size_bytes: 10_000,
                ..Default::default()
            })
            .collect();
        s.apply_static(stat, now);
        s
    }

    fn names(m: &TableModel) -> Vec<String> {
        (0..m.len())
            .map(|i| m.row(i).unwrap().name.to_string())
            .collect()
    }

    fn is_sorted_by(m: &TableModel, s: &Store) -> bool {
        (1..m.len()).all(|i| m.compare(s, m.order[i - 1], m.order[i]) != Ordering::Greater)
    }

    #[test]
    fn selection_moves_past_removed_rows() {
        let s = store(10);
        let mut m = TableModel::new(SortState::default());
        m.rebuild(&s);
        let at = |m: &TableModel, i: usize| m.row(i).unwrap().hash;
        // Remove rows 3..=5: row 6 is selected next.
        m.click(3);
        let removed: Vec<InfoHash> = (3..=5).map(|i| at(&m, i)).collect();
        assert_eq!(m.select_after_removal(&s, &removed), Some(6));
        assert_eq!(m.selection.hashes(), vec![at(&m, 6)]);
        // Removing the last rows falls back to the one above.
        let removed: Vec<InfoHash> = (8..10).map(|i| at(&m, i)).collect();
        assert_eq!(m.select_after_removal(&s, &removed), Some(7));
        // Removing everything clears the selection.
        let all: Vec<InfoHash> = (0..10).map(|i| at(&m, i)).collect();
        assert_eq!(m.select_after_removal(&s, &all), None);
        assert!(m.selection.is_empty());
    }

    #[test]
    fn sorts_and_toggles() {
        let s = store(50);
        let mut m = TableModel::new(SortState::default());
        m.rebuild(&s);
        let n = names(&m);
        let mut sorted = n.clone();
        sorted.sort();
        assert_eq!(n, sorted);
        let sort = m.toggle_sort(&s, ColumnId::Down);
        assert!(sort.descending, "rates sort biggest first");
        assert!(is_sorted_by(&m, &s));
        let first = s.hot(s.id(&m.row(0).unwrap().hash).unwrap()).down_rate;
        assert!(first >= s.hot(s.id(&m.row(49).unwrap().hash).unwrap()).down_rate);
        m.toggle_sort(&s, ColumnId::Down);
        assert!(!m.sort().descending);
        m.toggle_sort(&s, ColumnId::Status);
        assert!(is_sorted_by(&m, &s));
    }

    #[test]
    fn deltas_keep_order_incrementally_and_in_bulk() {
        let mut s = store(200);
        let mut m = TableModel::new(SortState {
            column: ColumnId::Down,
            descending: true,
        });
        m.rebuild(&s);
        let now = Instant::now();
        // A few changes: incremental path.
        let rows = vec![SlimRow {
            hash: hash(5),
            state: 1,
            open: true,
            active: true,
            down_rate: 999_999,
            ..Default::default()
        }];
        let d = s.apply_slim(rows, Scope::Subset, now);
        assert!(m.apply(&s, &d));
        assert_eq!(m.row(0).unwrap().hash, hash(5).parse().unwrap());
        assert!(is_sorted_by(&m, &s));
        // Many changes: full re-sort path.
        let rows = (0..200)
            .map(|i| SlimRow {
                hash: hash(i),
                state: 1,
                open: true,
                active: true,
                down_rate: (i as u64 * 13) % 777,
                ..Default::default()
            })
            .collect();
        let d = s.apply_slim(rows, Scope::All, now);
        m.apply(&s, &d);
        assert!(is_sorted_by(&m, &s));
        // Removal and addition.
        let rows = (1..201)
            .map(|i| SlimRow {
                hash: hash(i),
                state: 1,
                open: true,
                ..Default::default()
            })
            .collect();
        let d = s.apply_slim(rows, Scope::All, now);
        m.apply(&s, &d);
        assert_eq!(m.len(), 200);
        assert!(m.index_of(&s, &hash(0).parse().unwrap()).is_none());
        assert!(is_sorted_by(&m, &s));
    }

    #[test]
    fn freezing_defers_resorting() {
        let mut s = store(20);
        let mut m = TableModel::new(SortState {
            column: ColumnId::Down,
            descending: true,
        });
        m.rebuild(&s);
        let top = m.row(0).unwrap().hash;
        m.set_frozen(&s, true);
        let rows = vec![SlimRow {
            hash: hash(19),
            state: 1,
            open: true,
            active: true,
            down_rate: 5_000_000,
            ..Default::default()
        }];
        let d = s.apply_slim(rows, Scope::Subset, Instant::now());
        m.apply(&s, &d);
        assert_eq!(m.row(0).unwrap().hash, top, "order holds while frozen");
        assert_eq!(
            m.row(m.index_of(&s, &hash(19).parse().unwrap()).unwrap())
                .unwrap()
                .down
                .as_ref(),
            "4.8 MiB/s",
            "values still update"
        );
        m.set_frozen(&s, false);
        assert_eq!(m.row(0).unwrap().hash, hash(19).parse().unwrap());
    }

    #[test]
    fn selection_survives_resorting_and_follows_removal() {
        let mut s = store(10);
        let mut m = TableModel::new(SortState::default());
        m.rebuild(&s);
        m.click(2);
        m.extend_to(&s, 4);
        assert_eq!(m.selection.len(), 3);
        let selected: HashSet<_> = m.selection.hashes().into_iter().collect();
        m.toggle_sort(&s, ColumnId::Down);
        assert_eq!(
            m.selection.hashes().into_iter().collect::<HashSet<_>>(),
            selected
        );
        m.toggle(0);
        assert_eq!(
            m.selection.len(),
            if selected.contains(&m.row(0).unwrap().hash) {
                2
            } else {
                4
            }
        );
        m.select_all();
        assert_eq!(m.selection.len(), 10);
        m.clear_selection();
        assert!(m.selection.is_empty());

        // Keyboard focus.
        assert_eq!(m.move_focus(&s, 1, false), Some(0));
        assert_eq!(m.move_focus(&s, 3, true), Some(3));
        assert_eq!(m.selection.len(), 4);
        assert_eq!(m.move_focus(&s, 100, false), Some(9));
        assert_eq!(m.move_focus(&s, -100, false), Some(0));

        // Removing the focused row focuses the one now in its place.
        m.click(3);
        let removed = m.row(3).unwrap().hash;
        let next = m.row(4).unwrap().hash;
        let keep: Vec<SlimRow> = (0..10)
            .filter(|i| hash(*i).parse::<InfoHash>().unwrap() != removed)
            .map(|i| SlimRow {
                hash: hash(i),
                state: 1,
                open: true,
                active: i % 3 != 0,
                down_rate: (i as u64 * 37) % 1000,
                completed_bytes: i as u64 * 10,
                ..Default::default()
            })
            .collect();
        let d = s.apply_slim(keep, Scope::All, Instant::now());
        m.apply(&s, &d);
        assert_eq!(m.selection.focus(), Some(next));
        assert!(m.selection.contains(&next));
    }

    #[test]
    fn ten_thousand_rows_sort_quickly() {
        let s = store(10_000);
        let mut m = TableModel::new(SortState::default());
        m.rebuild(&s);
        for col in [
            ColumnId::Name,
            ColumnId::Down,
            ColumnId::Status,
            ColumnId::Progress,
            ColumnId::Added,
        ] {
            let t = Instant::now();
            m.toggle_sort(&s, col);
            let e = t.elapsed();
            assert!(is_sorted_by(&m, &s));
            if !cfg!(debug_assertions) {
                assert!(e.as_millis() < 50, "NFR-3: sorting by {col:?} took {e:?}");
            }
        }
    }
}

#[cfg(test)]
mod bench {
    use super::*;
    use blackbird_core::rows::{SlimRow, StaticRow};
    use blackbird_core::store::Scope;
    use std::time::Instant;

    /// UI-thread cost of one busy Active poll: 2,500 of 10k rows change rates.
    #[test]
    fn apply_cost_for_a_busy_tick() {
        let n = 10_000;
        let hash = |i: usize| format!("{i:040X}");
        let mut s = Store::default();
        let now = Instant::now();
        s.apply_slim(
            (0..n)
                .map(|i| SlimRow {
                    hash: hash(i),
                    state: 1,
                    open: true,
                    active: true,
                    ..Default::default()
                })
                .collect(),
            Scope::All,
            now,
        );
        s.apply_static(
            (0..n)
                .map(|i| StaticRow {
                    hash: hash(i),
                    name: format!("t{i}"),
                    size_bytes: 1 << 30,
                    ..Default::default()
                })
                .collect(),
            now,
        );
        let mut m = TableModel::new(SortState::default());
        m.rebuild(&s);
        let rows = (0..n)
            .step_by(4)
            .map(|i| SlimRow {
                hash: hash(i),
                state: 1,
                open: true,
                active: true,
                down_rate: 1000 + i as u64,
                up_rate: 7,
                completed_bytes: i as u64,
                ..Default::default()
            })
            .collect();
        let d = s.apply_slim(rows, Scope::Active, now);
        let t = Instant::now();
        m.apply(&s, &d);
        eprintln!(
            "model.apply for {} changed rows: {:?}",
            d.changed.len(),
            t.elapsed()
        );
    }
}

#[cfg(test)]
mod filter_tests {
    use super::*;
    use crate::table::filter::{Filter, StatusFilter, TrackerFilter};
    use blackbird_core::rows::{SlimRow, StaticRow};
    use blackbird_core::store::Scope;
    use std::time::Instant;

    fn hash(i: usize) -> String {
        format!("{i:040X}")
    }

    /// 30 torrents: i%3 → seeding / downloading / paused; i%2 → category; i%5 → tracker.
    fn store() -> Store {
        let mut s = Store::default();
        let now = Instant::now();
        let slim = (0..30)
            .map(|i| SlimRow {
                hash: hash(i),
                state: 1,
                open: true,
                active: i % 3 != 2,
                complete: i % 3 == 0,
                completed_bytes: if i % 3 == 0 { 100 } else { 10 },
                ..Default::default()
            })
            .collect();
        s.apply_slim(slim, Scope::All, now);
        let stat = (0..30)
            .map(|i| StaticRow {
                hash: hash(i),
                name: format!("{} release {i}", if i < 10 { "Ubuntu" } else { "Debian" }),
                size_bytes: 100,
                category: if i % 2 == 0 {
                    "Linux ISOs".into()
                } else {
                    String::new()
                },
                directory: format!("/mnt/tank/{}", i % 2),
                tracker_urls: format!("https://bt{}.tracker{}.example.org/announce|", i, i % 5),
                ..Default::default()
            })
            .collect();
        s.apply_static(stat, now);
        s
    }

    fn model(s: &Store) -> TableModel {
        let mut m = TableModel::new(SortState::default());
        m.rebuild(s);
        m
    }

    #[test]
    fn status_filters_group_the_statuses() {
        let s = store();
        let mut m = model(&s);
        m.set_filter(
            &s,
            Filter {
                status: Some(StatusFilter::Seeding),
                ..Default::default()
            },
        );
        assert_eq!(m.len(), 10);
        m.set_filter(
            &s,
            Filter {
                status: Some(StatusFilter::Downloading),
                ..Default::default()
            },
        );
        assert_eq!(m.len(), 10, "downloading and stalled (i % 3 == 1)");
        m.set_filter(
            &s,
            Filter {
                status: Some(StatusFilter::Paused),
                ..Default::default()
            },
        );
        assert_eq!(m.len(), 10);
        m.set_filter(&s, Filter::default());
        assert_eq!(m.len(), 30);
    }

    #[test]
    fn sections_combine_and_query_terms() {
        let s = store();
        let mut m = model(&s);
        let f = Filter {
            status: Some(StatusFilter::Seeding),
            category: Some("Linux ISOs".into()),
            ..Default::default()
        };
        m.set_filter(&s, f);
        // i%3==0 and i%2==0 → i%6==0 → 5 rows.
        assert_eq!(m.len(), 5);
        m.set_filter(
            &s,
            Filter {
                query: "ubuntu release".into(),
                ..Default::default()
            },
        );
        assert_eq!(m.len(), 10);
        m.set_filter(
            &s,
            Filter {
                query: "ubuntu path:/mnt/tank/1".into(),
                ..Default::default()
            },
        );
        assert_eq!(m.len(), 5);
        m.set_filter(
            &s,
            Filter {
                query: format!("hash:{}", hash(7)),
                ..Default::default()
            },
        );
        assert_eq!(m.len(), 1);
        m.set_filter(
            &s,
            Filter {
                query: "tracker:tracker3".into(),
                ..Default::default()
            },
        );
        assert_eq!(m.len(), 6);
        m.set_filter(
            &s,
            Filter {
                query: "cat:linux".into(),
                ..Default::default()
            },
        );
        assert_eq!(m.len(), 15);
        m.set_filter(
            &s,
            Filter {
                tracker: Some(TrackerFilter::Group("example.org".into())),
                ..Default::default()
            },
        );
        assert_eq!(m.len(), 30, "subdomains collapse to the registrable domain");
    }

    #[test]
    fn facets_count_against_the_other_sections() {
        let s = store();
        let mut m = model(&s);
        m.set_filter(
            &s,
            Filter {
                category: Some("Linux ISOs".into()),
                ..Default::default()
            },
        );
        let f = m.facets().clone();
        // Status counts honour the category filter…
        assert_eq!((f.all, f.status[&StatusFilter::Seeding]), (15, 5));
        // …but category counts ignore it (so the user can switch category).
        assert_eq!(
            f.categories,
            vec![(String::new(), 15), ("Linux ISOs".into(), 15)]
        );
        m.faceted = false;
        m.set_filter(
            &s,
            Filter {
                category: Some("Linux ISOs".into()),
                ..Default::default()
            },
        );
        assert_eq!(m.facets().all, 30, "unfaceted counts are raw totals");
    }

    #[test]
    fn rows_enter_and_leave_as_status_changes() {
        let mut s = store();
        let mut m = model(&s);
        m.set_filter(
            &s,
            Filter {
                status: Some(StatusFilter::Paused),
                ..Default::default()
            },
        );
        assert_eq!(m.len(), 10);
        // Resume a paused torrent (i = 2): it leaves the Paused filter.
        let rows = vec![SlimRow {
            hash: hash(2),
            state: 1,
            open: true,
            active: true,
            completed_bytes: 10,
            ..Default::default()
        }];
        let d = s.apply_slim(rows, Scope::Subset, Instant::now());
        m.apply(&s, &d);
        assert_eq!(m.len(), 9);
        assert!(m.index_of(&s, &hash(2).parse().unwrap()).is_none());
        assert_eq!(m.facets().status[&StatusFilter::Downloading], 11);
    }

    #[test]
    fn typing_filters_ten_thousand_rows_fast() {
        let mut s = Store::default();
        let now = Instant::now();
        let n = 10_000;
        s.apply_slim(
            (0..n)
                .map(|i| SlimRow {
                    hash: hash(i),
                    state: 1,
                    open: true,
                    ..Default::default()
                })
                .collect(),
            Scope::All,
            now,
        );
        s.apply_static(
            (0..n)
                .map(|i| StaticRow {
                    hash: hash(i),
                    name: format!("archlinux-2026.{:02}.{i:05}-x86_64.iso", i % 12),
                    size_bytes: 1,
                    ..Default::default()
                })
                .collect(),
            now,
        );
        let mut m = model(&s);
        let mut worst = std::time::Duration::ZERO;
        let typed = "x86_64 2026.03";
        for k in 1..=typed.len() {
            let t = Instant::now();
            m.set_filter(
                &s,
                Filter {
                    query: typed[..k].into(),
                    ..Default::default()
                },
            );
            worst = worst.max(t.elapsed());
        }
        assert!(!m.is_empty() && m.len() < n);
        eprintln!("worst keystroke over 10k rows: {worst:?}");
        if !cfg!(debug_assertions) {
            assert!(worst.as_millis() < 16, "NFR-4: {worst:?}");
        }
    }
}
