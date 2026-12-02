//! The client-managed queue (plan E10). rtorrent has no download queue, so Blackbird keeps
//! one: positions live on the daemon (`d.custom=rstorrent.qpos`), waiting torrents are
//! stopped and marked `rstorrent.queued=1`, and `rstorrent.forced=1` bypasses the queue.
//! Everything here is pure; the engine applies the decisions.

use std::collections::HashSet;

use crate::InfoHash;

pub const POSITION_KEY: &str = "rstorrent.qpos";
pub const QUEUED_KEY: &str = "rstorrent.queued";
pub const FORCED_KEY: &str = "rstorrent.forced";

/// Queue settings (E10.1). A limit of 0 means unlimited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueueConfig {
    pub max_downloads: u32,
    pub max_seeds: u32,
    /// Torrents slower than this (KiB/s) for `slow_minutes` don't take a slot; 0 counts all.
    pub slow_kib: u32,
    pub slow_minutes: u32,
}

impl Default for QueueConfig {
    fn default() -> Self {
        QueueConfig {
            max_downloads: 5,
            max_seeds: 0,
            slow_kib: 0,
            slow_minutes: 2,
        }
    }
}

/// One torrent as the queue sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Candidate {
    pub hash: InfoHash,
    pub position: u32,
    pub complete: bool,
    /// Started and active.
    pub running: bool,
    /// Waiting in the queue (`rstorrent.queued=1`).
    pub queued: bool,
    pub forced: bool,
    /// Has been below the slow threshold long enough.
    pub slow: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Decision {
    /// Queued torrents to start.
    pub start: Vec<InfoHash>,
    /// Running torrents to stop and mark queued.
    pub hold: Vec<InfoHash>,
}

/// Which torrents should run (E10.1). Downloads and seeds are queued separately. Paused
/// and stopped torrents aren't in the queue at all; forced ones run regardless; slow
/// running ones keep running without taking a slot.
pub fn decide(candidates: &[Candidate], cfg: &QueueConfig) -> Decision {
    let mut d = Decision::default();
    for (complete, limit) in [(false, cfg.max_downloads), (true, cfg.max_seeds)] {
        let mut members: Vec<&Candidate> = candidates
            .iter()
            .filter(|c| c.complete == complete && !c.forced && (c.running || c.queued))
            .collect();
        members.sort_by_key(|c| (c.position, c.hash));
        let mut slots = if limit == 0 {
            usize::MAX
        } else {
            limit as usize
        };
        for c in members {
            if c.running && c.slow {
                continue;
            }
            if slots > 0 {
                slots -= 1;
                if !c.running {
                    d.start.push(c.hash);
                }
            } else if c.running {
                d.hold.push(c.hash);
            }
        }
    }
    d
}

/// Dense positions 1..N (E10.1): order by current position (missing ones last, by when
/// they were added), then return only the positions that change.
pub fn repair(rows: &[(InfoHash, Option<u32>, i64)]) -> Vec<(InfoHash, u32)> {
    let mut sorted: Vec<&(InfoHash, Option<u32>, i64)> = rows.iter().collect();
    sorted.sort_by_key(|(h, pos, added)| (pos.unwrap_or(u32::MAX), *added, *h));
    sorted
        .iter()
        .enumerate()
        .filter_map(|(i, (h, pos, _))| {
            let want = i as u32 + 1;
            (*pos != Some(want)).then_some((*h, want))
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueMove {
    Up,
    Down,
    Top,
    Bottom,
    /// Drag and drop: put the selection just before this torrent (or at the end).
    Before(Option<InfoHash>),
}

/// Reorder `order` (queue order, first = position 1) moving `selected` as a block that
/// keeps its relative order (E10.2).
pub fn reorder(order: &[InfoHash], selected: &HashSet<InfoHash>, mv: QueueMove) -> Vec<InfoHash> {
    let picked: Vec<InfoHash> = order
        .iter()
        .filter(|h| selected.contains(h))
        .copied()
        .collect();
    let rest: Vec<InfoHash> = order
        .iter()
        .filter(|h| !selected.contains(h))
        .copied()
        .collect();
    match mv {
        QueueMove::Top => picked.into_iter().chain(rest).collect(),
        QueueMove::Bottom => rest.into_iter().chain(picked).collect(),
        QueueMove::Before(target) => {
            let at = target
                .and_then(|t| rest.iter().position(|h| *h == t))
                .unwrap_or(rest.len());
            let mut out = rest[..at].to_vec();
            out.extend(picked);
            out.extend_from_slice(&rest[at..]);
            out
        }
        QueueMove::Up => {
            let mut out = order.to_vec();
            for i in 1..out.len() {
                if selected.contains(&out[i]) && !selected.contains(&out[i - 1]) {
                    out.swap(i, i - 1);
                }
            }
            out
        }
        QueueMove::Down => {
            let mut out = order.to_vec();
            for i in (0..out.len().saturating_sub(1)).rev() {
                if selected.contains(&out[i]) && !selected.contains(&out[i + 1]) {
                    out.swap(i, i + 1);
                }
            }
            out
        }
    }
}

/// Positions to write so that `new` (first = 1) holds, given the current ones.
pub fn position_changes(
    new: &[InfoHash],
    current: impl Fn(&InfoHash) -> Option<u32>,
) -> Vec<(InfoHash, u32)> {
    new.iter()
        .enumerate()
        .filter_map(|(i, h)| {
            let want = i as u32 + 1;
            (current(h) != Some(want)).then_some((*h, want))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(i: u8) -> InfoHash {
        InfoHash([i; 20])
    }

    fn cand(i: u8, position: u32, running: bool, queued: bool) -> Candidate {
        Candidate {
            hash: h(i),
            position,
            complete: false,
            running,
            queued,
            forced: false,
            slow: false,
        }
    }

    #[test]
    fn fills_free_slots_in_position_order() {
        let cfg = QueueConfig {
            max_downloads: 2,
            ..Default::default()
        };
        let c = vec![
            cand(1, 3, false, true),
            cand(2, 1, true, false),
            cand(3, 2, false, true),
            cand(4, 4, false, false),
        ];
        let d = decide(&c, &cfg);
        assert_eq!(
            d.start,
            vec![h(3)],
            "position 2 gets the free slot; 4 is stopped, not queued"
        );
        assert!(d.hold.is_empty());
    }

    #[test]
    fn holds_lower_priority_runners_when_over_the_limit() {
        let cfg = QueueConfig {
            max_downloads: 1,
            ..Default::default()
        };
        let mut c = vec![
            cand(1, 1, true, false),
            cand(2, 2, true, false),
            cand(3, 3, true, false),
        ];
        c[2].forced = true;
        let d = decide(&c, &cfg);
        assert_eq!(
            d.hold,
            vec![h(2)],
            "forced torrents don't count and are never held"
        );
        // A slow runner keeps running but frees its slot.
        c[0].slow = true;
        let d = decide(&c, &cfg);
        assert!(d.hold.is_empty() && d.start.is_empty());
    }

    #[test]
    fn seeds_have_their_own_limit() {
        let cfg = QueueConfig {
            max_downloads: 1,
            max_seeds: 1,
            ..Default::default()
        };
        let mut seed = cand(5, 1, true, false);
        seed.complete = true;
        let mut seed2 = cand(6, 2, false, true);
        seed2.complete = true;
        let d = decide(&[cand(1, 1, true, false), seed, seed2], &cfg);
        assert_eq!(d, Decision::default());
        let d = decide(
            &[seed2],
            &QueueConfig {
                max_seeds: 0,
                ..cfg
            },
        );
        assert_eq!(d.start, vec![h(6)], "0 is unlimited");
    }

    #[test]
    fn repair_makes_positions_dense() {
        let rows = vec![
            (h(1), Some(5), 10),
            (h(2), None, 1),
            (h(3), Some(5), 20),
            (h(4), Some(1), 30),
        ];
        let mut changes = repair(&rows);
        changes.sort();
        assert_eq!(
            changes,
            vec![(h(1), 2), (h(2), 4), (h(3), 3)],
            "h(4) keeps 1"
        );
        assert!(repair(&[(h(1), Some(1), 0), (h(2), Some(2), 0)]).is_empty());
    }

    #[test]
    fn moves_keep_the_block_together() {
        let order: Vec<InfoHash> = (1..=6).map(h).collect();
        let sel: HashSet<InfoHash> = [h(3), h(5)].into();
        let ids = |v: Vec<InfoHash>| v.iter().map(|x| x.0[0]).collect::<Vec<_>>();
        assert_eq!(
            ids(reorder(&order, &sel, QueueMove::Up)),
            vec![1, 3, 2, 5, 4, 6]
        );
        assert_eq!(
            ids(reorder(&order, &sel, QueueMove::Down)),
            vec![1, 2, 4, 3, 6, 5]
        );
        assert_eq!(
            ids(reorder(&order, &sel, QueueMove::Top)),
            vec![3, 5, 1, 2, 4, 6]
        );
        assert_eq!(
            ids(reorder(&order, &sel, QueueMove::Bottom)),
            vec![1, 2, 4, 6, 3, 5]
        );
        assert_eq!(
            ids(reorder(&order, &sel, QueueMove::Before(Some(h(2))))),
            vec![1, 3, 5, 2, 4, 6]
        );
        assert_eq!(
            ids(reorder(&order, &sel, QueueMove::Before(None))),
            vec![1, 2, 4, 6, 3, 5]
        );
        // Already at the top: Up does nothing.
        let sel: HashSet<InfoHash> = [h(1), h(2)].into();
        assert_eq!(
            ids(reorder(&order, &sel, QueueMove::Up)),
            vec![1, 2, 3, 4, 5, 6]
        );
        let new = reorder(&order, &[h(6)].into(), QueueMove::Top);
        let changes = position_changes(&new, |x| Some(x.0[0] as u32));
        assert_eq!(changes.len(), 6, "everyone shifts down one");
    }
}
