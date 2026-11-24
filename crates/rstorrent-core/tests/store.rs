//! Store semantics and performance (plan E2.1, E2.3).

use std::time::{Duration, Instant};

use rstorrent_core::rows::{SlimRow, StaticRow, SwarmRow};
use rstorrent_core::store::{Changed, Scope, flag};
use rstorrent_core::{InfoHash, Status, Store};

fn hash(i: usize) -> String {
    format!("{i:040X}")
}

fn slim(i: usize) -> SlimRow {
    SlimRow {
        hash: hash(i),
        state: 1,
        open: true,
        active: true,
        ..Default::default()
    }
}

fn stat(i: usize, size: u64) -> StaticRow {
    StaticRow {
        hash: hash(i),
        name: format!("torrent {i}"),
        size_bytes: size,
        category: ["Linux ISOs", "Media", ""][i % 3].into(),
        tracker_urls: format!("https://tracker{}.example/announce|", i % 5),
        ..Default::default()
    }
}

#[test]
fn full_polls_add_and_remove() {
    let mut s = Store::default();
    let now = Instant::now();
    let d = s.apply_slim((0..10).map(slim).collect(), Scope::All, now);
    assert_eq!((d.added.len(), d.removed.len()), (10, 0));
    assert_eq!(s.needs_static().len(), 10);
    let d = s.apply_slim((2..12).map(slim).collect(), Scope::All, now);
    assert_eq!((d.added.len(), d.removed.len()), (2, 2));
    assert_eq!(s.len(), 10);
    // Freed ids are reused.
    let max = s.ids().map(|id| id.0).max().unwrap();
    assert!(max < 12, "ids should be reused, max id {max}");
    // A subset poll never adds or removes.
    let d = s.apply_slim(
        vec![
            slim(99),
            SlimRow {
                down_rate: 5,
                ..slim(3)
            },
        ],
        Scope::Subset,
        now,
    );
    assert!(d.added.is_empty() && d.removed.is_empty() && d.changed.len() == 1);
    assert_eq!(s.counts(), &s.recount());
}

#[test]
fn statuses_and_counts() {
    let mut s = Store::default();
    let now = Instant::now();
    let rows = vec![
        SlimRow {
            down_rate: 100,
            ..slim(0)
        }, // downloading
        SlimRow {
            complete: true,
            up_rate: 50,
            ..slim(1)
        }, // seeding
        SlimRow {
            active: false,
            ..slim(2)
        }, // paused, externally
        SlimRow {
            active: false,
            paused_by_us: "1".into(),
            ..slim(3)
        }, // paused by us
        SlimRow {
            state: 0,
            open: false,
            active: false,
            queued: "1".into(),
            ..slim(4)
        }, // queued
        SlimRow {
            hashing: 3,
            ..slim(5)
        }, // checking
        SlimRow {
            message: "Storage error: [disk full]".into(),
            ..slim(6)
        }, // errored
    ];
    s.apply_slim(rows, Scope::All, now);
    s.apply_static((0..7).map(|i| stat(i, 1000)).collect(), now);
    let st = |i: usize| {
        s.hot(s.id(&hash(i).parse::<InfoHash>().unwrap()).unwrap())
            .status
    };
    assert_eq!(
        (0..7).map(st).collect::<Vec<_>>(),
        vec![
            Status::Downloading,
            Status::Seeding,
            Status::Paused,
            Status::Paused,
            Status::Queued,
            Status::Checking,
            Status::Errored
        ]
    );
    let ext = |i: usize| {
        s.hot(s.id(&hash(i).parse::<InfoHash>().unwrap()).unwrap())
            .has(flag::EXTERNAL_PAUSE)
    };
    assert!(ext(2) && !ext(3), "only untagged pauses are external (F6)");
    let c = s.counts();
    assert_eq!(
        (
            c.status(Status::Paused),
            c.status(Status::Downloading),
            c.down_rate,
            c.up_rate
        ),
        (2, 1, 100, 50)
    );
    assert_eq!(c.by_category.values().sum::<u32>(), 7);
    assert_eq!(c.by_tracker.len(), 5);
    assert_eq!(c, &s.recount());
}

#[test]
fn closed_torrents_keep_their_completion() {
    let mut s = Store::default();
    let now = Instant::now();
    s.apply_slim(
        vec![SlimRow {
            complete: true,
            completed_bytes: 1000,
            ..slim(0)
        }],
        Scope::All,
        now,
    );
    s.apply_static(vec![stat(0, 1000)], now);
    let id = s.ids().next().unwrap();
    assert_eq!(s.hot(id).status, Status::Seeding);
    // Stopped and closed: rtorrent now reports complete=0 and 0 bytes (F5).
    s.apply_slim(
        vec![SlimRow {
            state: 0,
            open: false,
            active: false,
            ..slim(0)
        }],
        Scope::All,
        now,
    );
    assert_eq!(
        (s.hot(id).status, s.hot(id).completed),
        (Status::Completed, 1000)
    );
    // A torrent we never saw open but that finished in this daemon's lifetime.
    s.apply_slim(
        vec![
            slim(0),
            SlimRow {
                state: 0,
                open: false,
                active: false,
                ..slim(1)
            },
        ],
        Scope::All,
        now,
    );
    s.apply_static(
        vec![StaticRow {
            finished_at: 1_700_000_000,
            ..stat(1, 500)
        }],
        now,
    );
    let id1 = s.id(&hash(1).parse().unwrap()).unwrap();
    assert_eq!(
        (s.hot(id1).status, s.hot(id1).progress()),
        (Status::Completed, 1.0)
    );
}

#[test]
fn active_scope_zeroes_rows_that_left_the_view() {
    let mut s = Store::default();
    let now = Instant::now();
    s.apply_slim((0..3).map(slim).collect(), Scope::All, now);
    s.apply_slim(
        vec![
            SlimRow {
                down_rate: 9,
                ..slim(0)
            },
            SlimRow {
                up_rate: 4,
                ..slim(1)
            },
        ],
        Scope::Active,
        now,
    );
    assert_eq!((s.counts().down_rate, s.counts().up_rate), (9, 4));
    let d = s.apply_slim(
        vec![SlimRow {
            down_rate: 7,
            ..slim(0)
        }],
        Scope::Active,
        now,
    );
    assert_eq!((s.counts().down_rate, s.counts().up_rate), (7, 0));
    assert_eq!(d.changed.len(), 2);
    assert!(d.changed.iter().all(|(_, c)| c.contains(Changed::RATES)));
}

#[test]
fn stalls_after_a_minute_without_download() {
    let mut s = Store::default();
    let t0 = Instant::now();
    s.apply_slim(
        vec![SlimRow {
            down_rate: 10,
            ..slim(0)
        }],
        Scope::All,
        t0,
    );
    s.apply_static(vec![stat(0, 10_000)], t0);
    let id = s.ids().next().unwrap();
    s.apply_slim(vec![slim(0)], Scope::All, t0);
    assert_eq!(s.hot(id).status, Status::Downloading);
    assert!(s.tick(t0 + Duration::from_secs(30)).is_empty());
    let d = s.tick(t0 + Duration::from_secs(61));
    assert_eq!(d.changed, vec![(id, Changed::STATUS)]);
    assert_eq!(
        d.transitions,
        vec![(id, Status::Downloading, Status::Stalled)]
    );
    assert_eq!(s.hot(id).status, Status::Stalled);
    s.apply_slim(
        vec![SlimRow {
            down_rate: 1,
            ..slim(0)
        }],
        Scope::All,
        t0 + Duration::from_secs(62),
    );
    assert_eq!(s.hot(id).status, Status::Downloading);
}

#[test]
fn swarm_and_tracker_failure() {
    let mut s = Store::default();
    let now = Instant::now();
    s.apply_slim(
        vec![SlimRow {
            message: "Tracker: [Couldn't connect]".into(),
            ..slim(0)
        }],
        Scope::All,
        now,
    );
    s.apply_static(vec![stat(0, 100)], now);
    let id = s.ids().next().unwrap();
    assert_eq!(
        s.hot(id).status,
        Status::Downloading,
        "a tracker message alone is not an error"
    );
    s.apply_swarm(
        vec![SwarmRow {
            hash: hash(0),
            scrape: "1:40:7:0|0:99:99:0|".into(),
        }],
        now,
    );
    assert_eq!(
        (s.cold(id).swarm_seeds, s.cold(id).swarm_peers),
        (Some(40), Some(7)),
        "disabled trackers are ignored"
    );
    s.apply_swarm(
        vec![SwarmRow {
            hash: hash(0),
            scrape: "1:0:0:3|".into(),
        }],
        now,
    );
    assert_eq!(
        s.hot(id).status,
        Status::Errored,
        "all trackers failing and no peers"
    );
}

#[test]
fn optimistic_updates_and_revert() {
    let mut s = Store::default();
    let now = Instant::now();
    s.apply_slim(
        vec![SlimRow {
            down_rate: 50,
            ..slim(0)
        }],
        Scope::All,
        now,
    );
    let id = s.ids().next().unwrap();
    let (_, before) = s.set_optimistic(id, true, false, now).unwrap();
    assert_eq!(
        (s.hot(id).status, s.counts().down_rate),
        (Status::Paused, 0)
    );
    s.revert_optimistic(id, before, now);
    assert_eq!(
        (s.hot(id).status, s.counts().down_rate),
        (Status::Downloading, 50)
    );
    assert_eq!(s.counts(), &s.recount());
}

#[test]
fn randomized_counts_always_match_a_recount() {
    let mut rng = fastrand::Rng::with_seed(9);
    let mut s = Store::default();
    let start = Instant::now();
    for step in 0..300 {
        let now = start + Duration::from_secs(step);
        let n = rng.usize(0..200);
        let rows: Vec<SlimRow> = (0..n)
            .map(|_| {
                let i = rng.usize(0..300);
                SlimRow {
                    hash: hash(i),
                    state: rng.i64(0..2),
                    open: rng.bool(),
                    active: rng.bool(),
                    complete: rng.bool(),
                    hashing: if rng.u8(..20) == 0 { 1 } else { 0 },
                    down_rate: if rng.bool() { rng.u64(..1000) } else { 0 },
                    up_rate: rng.u64(..1000),
                    message: if rng.u8(..30) == 0 {
                        "Storage error: x".into()
                    } else {
                        String::new()
                    },
                    queued: if rng.bool() {
                        "1".into()
                    } else {
                        String::new()
                    },
                    ..Default::default()
                }
            })
            .collect();
        let scope = [Scope::All, Scope::Active, Scope::Subset][rng.usize(..3)];
        s.apply_slim(rows, scope, now);
        if rng.u8(..4) == 0 {
            let rows: Vec<StaticRow> = s
                .ids()
                .take(20)
                .map(|id| StaticRow {
                    hash: s.cold(id).hash.to_string(),
                    ..stat(rng.usize(0..300), rng.u64(..10_000))
                })
                .collect();
            s.apply_static(rows, now);
        }
        s.tick(now);
        assert_eq!(s.counts(), &s.recount(), "step {step}");
    }
}

#[test]
fn ten_thousand_rows_apply_fast() {
    let n = 10_000;
    let mut s = Store::default();
    let now = Instant::now();
    s.apply_slim((0..n).map(slim).collect(), Scope::All, now);
    s.apply_static((0..n).map(|i| stat(i, 1 << 30)).collect(), now);

    let unchanged: Vec<SlimRow> = (0..n).map(slim).collect();
    let t = Instant::now();
    let d = s.apply_slim(unchanged, Scope::All, now);
    let unchanged_time = t.elapsed();
    assert!(d.is_empty());

    let changed: Vec<SlimRow> = (0..n)
        .map(|i| SlimRow {
            down_rate: i as u64 + 1,
            completed_bytes: 7,
            ..slim(i)
        })
        .collect();
    let t = Instant::now();
    let d = s.apply_slim(changed, Scope::All, now);
    let changed_time = t.elapsed();
    assert_eq!(d.changed.len(), n);
    eprintln!("apply 10k slim rows: unchanged {unchanged_time:?}, all changed {changed_time:?}");
    if !cfg!(debug_assertions) {
        assert!(
            unchanged_time <= Duration::from_millis(10),
            "{unchanged_time:?}"
        );
        assert!(
            changed_time <= Duration::from_millis(25),
            "{changed_time:?}"
        );
    }
}
