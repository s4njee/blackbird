//! Export the shared status and derived-value cases from the Rust store.

use std::path::Path;
use std::time::{Duration, Instant};

use rstorrent_core::rows::{SlimRow, StaticRow, SwarmRow};
use rstorrent_core::store::{Scope, StoreConfig, flag};
use rstorrent_core::{Status, Store};
use serde::Serialize;
use serde_json::{Value, json};

const HASH: &str = "0000000000000000000000000000000000000001";
const OUTPUT: &str = "../../docs/spec/status-cases.json";

#[derive(Clone, Copy, Serialize)]
struct Sample {
    at_secs: u64,
    state: i64,
    open: bool,
    active: bool,
    complete: bool,
    hashing: i64,
    down_rate: u64,
    completed_bytes: u64,
    message: &'static str,
    peers: i64,
    seeds: i64,
    queued: &'static str,
    paused_by_us: &'static str,
}

const DOWNLOAD: Sample = Sample {
    at_secs: 0,
    state: 1,
    open: true,
    active: true,
    complete: false,
    hashing: 0,
    down_rate: 500,
    completed_bytes: 2_000,
    message: "",
    peers: 0,
    seeds: 4,
    queued: "",
    paused_by_us: "",
};
const CLOSED: Sample = Sample {
    state: 0,
    open: false,
    active: false,
    down_rate: 0,
    completed_bytes: 0,
    ..DOWNLOAD
};

fn export() -> String {
    let mut cases = Vec::new();
    for (state, sample, size, finished_at, tick_at) in [
        ("downloading", DOWNLOAD, 10_000, 0, 0),
        (
            "stalls_at_threshold",
            Sample {
                down_rate: 0,
                ..DOWNLOAD
            },
            10_000,
            0,
            60,
        ),
        (
            "below_stall_threshold",
            Sample {
                down_rate: 0,
                ..DOWNLOAD
            },
            10_000,
            0,
            59,
        ),
        (
            "fetching_metadata",
            Sample {
                down_rate: 0,
                ..DOWNLOAD
            },
            0,
            0,
            120,
        ),
        (
            "seeding",
            Sample {
                complete: true,
                completed_bytes: 10_000,
                ..DOWNLOAD
            },
            10_000,
            0,
            0,
        ),
        (
            "checking_over_storage_error",
            Sample {
                hashing: 2,
                message: "Storage failure",
                ..DOWNLOAD
            },
            10_000,
            0,
            0,
        ),
        (
            "storage_error",
            Sample {
                message: "Storage error: tracker metadata write failed",
                ..DOWNLOAD
            },
            10_000,
            0,
            0,
        ),
        (
            "tracker_message_no_peers",
            Sample {
                message: " Tracker: timed out ",
                ..DOWNLOAD
            },
            10_000,
            0,
            0,
        ),
        (
            "tracker_message_with_peers",
            Sample {
                message: "Tracker timed out",
                peers: 3,
                ..DOWNLOAD
            },
            10_000,
            0,
            0,
        ),
        (
            "tracker_message_while_seeding",
            Sample {
                message: "could not reach tracker",
                complete: true,
                ..DOWNLOAD
            },
            10_000,
            0,
            0,
        ),
        (
            "external_pause",
            Sample {
                active: false,
                ..DOWNLOAD
            },
            10_000,
            0,
            0,
        ),
        (
            "local_pause",
            Sample {
                active: false,
                paused_by_us: "1",
                ..DOWNLOAD
            },
            10_000,
            0,
            0,
        ),
        ("stopped_incomplete", CLOSED, 10_000, 0, 0),
        ("stopped_finished", CLOSED, 10_000, 1_700_000_000, 0),
        (
            "queued_complete",
            Sample {
                queued: "1",
                ..CLOSED
            },
            10_000,
            1_700_000_000,
            0,
        ),
    ] {
        let next = Sample {
            at_secs: 1,
            ..sample
        };
        for (swarm, scrape) in [
            ("none", ""),
            ("disabled", "0:22:4:3|malformed|"),
            ("failing", "1:4:3:4|1:8:2:1|"),
            ("mixed", "0:999:999:5|1:12:5:2|1:10:15:0|"),
            ("clamped", "1:-5:4294967296:-2|"),
        ] {
            cases.push(case(
                &format!("{state}_{swarm}"),
                size,
                finished_at,
                scrape,
                &[sample, next],
                tick_at.max(1),
            ));
        }
    }
    cases.push(case(
        "finished_open_then_closed",
        10_000,
        0,
        "",
        &[
            Sample {
                complete: true,
                completed_bytes: 10_000,
                ..DOWNLOAD
            },
            Sample {
                at_secs: 2,
                ..CLOSED
            },
        ],
        2,
    ));
    cases.push(case(
        "eta_uses_smoothed_rate_after_short_idle",
        10_000,
        0,
        "",
        &[
            DOWNLOAD,
            Sample {
                at_secs: 1,
                down_rate: 0,
                ..DOWNLOAD
            },
        ],
        1,
    ));
    cases.push(case(
        "eta_caps_at_u32_max",
        1 << 54,
        0,
        "",
        &[
            Sample {
                down_rate: 4,
                ..DOWNLOAD
            },
            Sample {
                at_secs: 1,
                down_rate: 4,
                ..DOWNLOAD
            },
        ],
        1,
    ));

    let config = StoreConfig::default();
    let mut doc = json!({
        "version": 1,
        "config": { "eta_alpha": config.eta_alpha, "stall_after_secs": config.stall_after_secs },
        "cases": cases,
    });
    doc.sort_all_objects();
    serde_json::to_string_pretty(&doc).unwrap() + "\n"
}

fn case(
    id: &str,
    size_bytes: u64,
    finished_at: i64,
    tracker_scrape: &str,
    samples: &[Sample],
    tick_at: u64,
) -> Value {
    let mut store = Store::default();
    let start = Instant::now();
    for (i, sample) in samples.iter().enumerate() {
        let now = start + Duration::from_secs(sample.at_secs);
        store.apply_slim(
            vec![SlimRow {
                hash: HASH.into(),
                state: sample.state,
                open: sample.open,
                active: sample.active,
                complete: sample.complete,
                hashing: sample.hashing,
                down_rate: sample.down_rate,
                completed_bytes: sample.completed_bytes,
                message: sample.message.into(),
                peers: sample.peers,
                seeds: sample.seeds,
                queued: sample.queued.into(),
                paused_by_us: sample.paused_by_us.into(),
                ..Default::default()
            }],
            Scope::All,
            now,
        );
        if i == 0 {
            store.apply_static(
                vec![StaticRow {
                    hash: HASH.into(),
                    size_bytes,
                    finished_at,
                    ..Default::default()
                }],
                now,
            );
            store.apply_swarm(
                vec![SwarmRow {
                    hash: HASH.into(),
                    scrape: tracker_scrape.into(),
                }],
                now,
            );
        }
    }
    store.tick(start + Duration::from_secs(tick_at));
    let key = store.id(&HASH.parse().unwrap()).unwrap();
    let (hot, cold) = (store.hot(key), store.cold(key));
    let status = match hot.status {
        Status::Downloading if hot.size == 0 => "Fetching metadata",
        state => state.label(),
    };
    json!({
        "id": id,
        "input": { "size_bytes": size_bytes, "finished_at": finished_at,
                   "tracker_scrape": tracker_scrape, "samples": samples, "tick_at_secs": tick_at },
        "output": { "status": status, "external_pause": hot.has(flag::EXTERNAL_PAUSE),
                    "eta_secs": hot.eta_secs, "swarm_seeds": cold.swarm_seeds, "swarm_peers": cold.swarm_peers },
    })
}

fn output_path() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(OUTPUT)
}

#[test]
fn shared_status_spec_is_current() {
    let expected = std::fs::read_to_string(output_path()).unwrap();
    assert!(
        expected == export(),
        "status-cases.json differs. Regenerate with cargo test -p rstorrent-core spec_export -- --ignored, then review the diff."
    );
}

#[test]
#[ignore = "updates the shared fixture"]
fn spec_export() {
    std::fs::write(output_path(), export()).unwrap();
}
