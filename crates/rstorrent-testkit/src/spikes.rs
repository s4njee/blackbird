//! Measurements behind the M0 spikes (plan E0.5). Each returns a Markdown report.
//!
//! - S1 [`audit`]: does every method rstorrent plans to use exist, and what does it return?
//! - S2 [`views`]: what does it cost to find "active" torrents with a daemon-side view?
//! - S3 [`bench`]: how expensive is `d.multicall2` over many torrents, XML vs JSON?

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use rtorrent_rpc::rows::{self, Cell, RowSink};
use rtorrent_rpc::{Call, Client, Protocol, Value, jsonrpc, xmlrpc};

use crate::docker;

/// Methods from plan §3.5 and the epics, grouped by how to probe them.
const DOWNLOAD_FIELDS: &[&str] = &[
    "d.hash",
    "d.name",
    "d.size_bytes",
    "d.completed_bytes",
    "d.left_bytes",
    "d.down.rate",
    "d.up.rate",
    "d.down.total",
    "d.up.total",
    "d.ratio",
    "d.state",
    "d.is_open",
    "d.is_active",
    "d.complete",
    "d.is_hash_checking",
    "d.hashing",
    "d.message",
    "d.peers_complete",
    "d.peers_accounted",
    "d.peers_connected",
    "d.peers_not_connected",
    "d.custom1",
    "d.load_date",
    "d.creation_date",
    "d.directory",
    "d.directory_base",
    "d.base_path",
    "d.chunk_size",
    "d.size_chunks",
    "d.completed_chunks",
    "d.bitfield",
    "d.chunks_seen",
    "d.priority",
    "d.throttle_name",
    "d.timestamp.started",
    "d.timestamp.finished",
    "d.tracker_size",
    "d.size_files",
    "d.is_multi_file",
    "d.is_private",
    "d.free_diskspace",
    "d.connection_current",
    "d.skip.total",
    "d.chunks_hashed",
];
const OTHER_METHODS: &[&str] = &[
    "d.multicall2",
    "t.multicall",
    "f.multicall",
    "p.multicall",
    "system.multicall",
    "d.start",
    "d.stop",
    "d.pause",
    "d.resume",
    "d.close",
    "d.erase",
    "d.check_hash",
    "d.tracker_announce",
    "d.tracker.insert",
    "d.custom.set",
    "d.custom1.set",
    "d.directory.set",
    "d.directory_base.set",
    "d.throttle_name.set",
    "d.update_priorities",
    "f.priority.set",
    "t.is_enabled.set",
    "p.banned.set",
    "p.disconnect",
    "load.raw",
    "load.raw_start",
    "load.raw_start_verbose",
    "load.start",
    "load.normal",
    "throttle.global_down.max_rate",
    "throttle.global_down.max_rate.set",
    "throttle.global_down.max_rate.set_kb",
    "throttle.global_up.max_rate.set",
    "throttle.global_down.rate",
    "throttle.global_down.total",
    "throttle.up.max",
    "throttle.down",
    "throttle.up",
    "dht.statistics",
    "network.listen.port",
    "network.port_range",
    "view.add",
    "view.filter",
    "view.filter_all",
    "view.list",
    "view.size",
    "system.client_version",
    "system.library_version",
    "system.api_version",
    "execute.throw",
    "execute.capture",
];
const TRACKER_FIELDS: &[&str] = &[
    "t.url",
    "t.group",
    "t.is_enabled",
    "t.is_busy",
    "t.scrape_complete",
    "t.scrape_incomplete",
    "t.scrape_downloaded",
    "t.activity_time_next",
    "t.activity_time_last",
    "t.failed_counter",
    "t.success_counter",
    "t.latest_event",
    "t.normal_interval",
    "t.type",
];
const FILE_FIELDS: &[&str] = &[
    "f.path",
    "f.frozen_path",
    "f.size_bytes",
    "f.size_chunks",
    "f.completed_chunks",
    "f.priority",
];
const PEER_FIELDS: &[&str] = &[
    "p.address",
    "p.port",
    "p.id",
    "p.client_version",
    "p.completed_percent",
    "p.down_rate",
    "p.up_rate",
    "p.down_total",
    "p.up_total",
    "p.is_encrypted",
    "p.is_incoming",
    "p.is_snubbed",
];

fn type_of(v: &Value) -> &'static str {
    match v {
        Value::Int(_) => "int",
        Value::Bool(_) => "bool",
        Value::Double(_) => "double",
        Value::String(_) => "string",
        Value::Base64(_) => "base64",
        Value::Array(_) => "array",
        Value::Struct(_) => "struct",
    }
}

fn sample(v: &Value) -> String {
    let s = match v {
        Value::String(s) => format!("{s:?}"),
        Value::Int(i) => i.to_string(),
        other => jsonrpc::to_json(other)
            .map(|j| j.to_string())
            .unwrap_or_default(),
    };
    let s = s.replace('|', "\\|");
    if s.chars().count() > 48 {
        format!("{}…", s.chars().take(47).collect::<String>())
    } else {
        s
    }
}

/// S1: method existence and return types, probed against a live daemon with torrents loaded.
pub async fn audit(client: &Client) -> Result<String> {
    let version = client.call("system.client_version", vec![]).await?;
    let methods: Vec<String> = client
        .call("system.listMethods", vec![])
        .await?
        .into_array()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect();
    let has = |m: &str| methods.iter().any(|x| x == m);

    // Pick a started, multi-file-or-not torrent with data so getters return something real.
    let rows = client
        .call(
            "d.multicall2",
            vec![
                "".into(),
                "main".into(),
                "d.hash=".into(),
                "d.state=".into(),
                "d.completed_bytes=".into(),
            ],
        )
        .await?
        .into_array()
        .unwrap_or_default();
    let target = rows
        .iter()
        .filter_map(|r| r.as_array())
        .find(|r| r[1].as_i64() == Some(1) && r[2].as_i64().unwrap_or(0) > 0)
        .or_else(|| rows.first().and_then(|r| r.as_array()))
        .and_then(|r| r[0].as_str().map(str::to_owned));
    let Some(hash) = target else {
        bail!("load some torrents first (rstorrent-testkit load)")
    };

    let mut out = String::new();
    writeln!(out, "# S1 — rtorrent field audit\n")?;
    writeln!(
        out,
        "Probed `{}` against rtorrent {} with {} torrents loaded. {} methods listed by `system.listMethods`.\n",
        client.endpoint(),
        version.as_str().unwrap_or("?"),
        rows.len(),
        methods.len()
    )?;

    writeln!(
        out,
        "## Download fields (`d.*`)\n\n| Method | Exists | Type | Sample |\n|---|---|---|---|"
    )?;
    let calls: Vec<Call> = DOWNLOAD_FIELDS
        .iter()
        .map(|m| Call::new(*m, vec![hash.as_str().into()]))
        .collect();
    let results = client.multicall(&calls).await?;
    for (m, r) in DOWNLOAD_FIELDS.iter().zip(results) {
        match r {
            Ok(v) => writeln!(out, "| `{m}` | yes | {} | {} |", type_of(&v), sample(&v))?,
            Err(e) => writeln!(
                out,
                "| `{m}` | {} | — | {} |",
                if has(m) { "yes" } else { "**no**" },
                sample(&Value::String(e.to_string()))
            )?,
        }
    }

    for (title, prefix, fields) in [
        ("Tracker fields (`t.multicall`)", "t", TRACKER_FIELDS),
        ("File fields (`f.multicall`)", "f", FILE_FIELDS),
        ("Peer fields (`p.multicall`)", "p", PEER_FIELDS),
    ] {
        writeln!(
            out,
            "\n## {title}\n\n| Method | Exists | Type | Sample |\n|---|---|---|---|"
        )?;
        let mut params: Vec<Value> = vec![hash.as_str().into(), "".into()];
        let ok: Vec<&str> = fields.iter().copied().filter(|m| has(m)).collect();
        params.extend(ok.iter().map(|m| Value::from(format!("{m}="))));
        let rows = client
            .call(&format!("{prefix}.multicall"), params)
            .await?
            .into_array()
            .unwrap_or_default();
        let first = rows.first().and_then(|r| r.as_array());
        for m in fields.iter() {
            match ok.iter().position(|x| x == m) {
                Some(i) => match first.and_then(|r| r.get(i)) {
                    Some(v) => writeln!(out, "| `{m}` | yes | {} | {} |", type_of(v), sample(v))?,
                    None => writeln!(out, "| `{m}` | yes | — | (no rows for this torrent) |")?,
                },
                None => writeln!(out, "| `{m}` | **no** | — | |")?,
            }
        }
    }

    writeln!(
        out,
        "\n## Commands and globals\n\n| Method | Exists |\n|---|---|"
    )?;
    for m in OTHER_METHODS {
        writeln!(out, "| `{m}` | {} |", if has(m) { "yes" } else { "**no**" })?;
    }

    // Units of the throttle setter: set 1048576 and read it back, then restore.
    writeln!(out, "\n## Probes\n")?;
    let before = client.call("throttle.global_down.max_rate", vec![]).await?;
    client
        .call(
            "throttle.global_down.max_rate.set",
            vec!["".into(), Value::Int(1_048_576)],
        )
        .await?;
    let after = client.call("throttle.global_down.max_rate", vec![]).await?;
    client
        .call(
            "throttle.global_down.max_rate.set",
            vec!["".into(), before.clone()],
        )
        .await?;
    writeln!(
        out,
        "- `throttle.global_down.max_rate.set 1048576` reads back as `{}` (so the unit is {}).",
        sample(&after),
        if after.as_i64() == Some(1_048_576) {
            "bytes/s"
        } else {
            "**not** bytes/s"
        }
    )?;
    let probe = |v: &Value| sample(v);
    let size_chunks = client
        .call("d.size_chunks", vec![hash.as_str().into()])
        .await?;
    let seen = client
        .call("d.chunks_seen", vec![hash.as_str().into()])
        .await?;
    let bitfield = client
        .call("d.bitfield", vec![hash.as_str().into()])
        .await?;
    writeln!(
        out,
        "- `d.size_chunks` = {}; `d.chunks_seen` has {} chars; `d.bitfield` has {} chars.",
        probe(&size_chunks),
        seen.as_str().map_or(0, str::len),
        bitfield.as_str().map_or(0, str::len)
    )?;
    let dht = client.call("dht.statistics", vec![]).await?;
    writeln!(
        out,
        "- `dht.statistics` (DHT disabled in the test daemon) returns: `{}`",
        probe(&dht)
    )?;
    // Torrent files are binary; JSON strings must be UTF-8. Send two invalid bytes.
    let mut body = br#"{"jsonrpc":"2.0","id":1,"method":"load.raw","params":["",""#.to_vec();
    body.extend_from_slice(&[0xff, 0xfe]);
    body.extend_from_slice(br#""]}"#);
    let json_raw = client
        .round_trip(&body, jsonrpc::CONTENT_TYPE)
        .await
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_else(|e| e.to_string());
    writeln!(
        out,
        "- `load.raw` over JSON-RPC with non-UTF-8 bytes: `{}`",
        sample(&Value::String(json_raw))
    )?;
    Ok(out)
}

/// Timing for one request shape.
pub struct Timing {
    pub label: String,
    pub rows: usize,
    pub bytes: usize,
    pub round_trip: Vec<Duration>,
    pub decode: Vec<Duration>,
    pub stream_decode: Vec<Duration>,
    pub daemon_cpu: Option<f64>,
}

fn median(v: &[Duration]) -> Duration {
    let mut v = v.to_vec();
    v.sort();
    v.get(v.len() / 2).copied().unwrap_or_default()
}

async fn measure(
    client: &Client,
    label: String,
    method: &str,
    params: Vec<Value>,
    repeats: usize,
) -> Result<Timing> {
    let (body, ct) = match client.protocol() {
        Protocol::Xml => (
            xmlrpc::encode_call(method, &params)?.into_bytes(),
            xmlrpc::CONTENT_TYPE,
        ),
        Protocol::Json => (
            jsonrpc::encode_call(1, method, &params)?,
            jsonrpc::CONTENT_TYPE,
        ),
    };
    let pid = docker::rtorrent_pid();
    let cpu0 = pid.and_then(docker::cpu_seconds);
    let mut t = Timing {
        label,
        rows: 0,
        bytes: 0,
        round_trip: vec![],
        decode: vec![],
        stream_decode: vec![],
        daemon_cpu: None,
    };
    for _ in 0..repeats {
        let start = Instant::now();
        let raw = client.round_trip(&body, ct).await?;
        t.round_trip.push(start.elapsed());
        let start = Instant::now();
        let v = match client.protocol() {
            Protocol::Xml => xmlrpc::decode_response(&raw)?,
            Protocol::Json => jsonrpc::decode_response(&raw)?,
        };
        t.decode.push(start.elapsed());
        if method == "d.multicall2" {
            let start = Instant::now();
            rows::decode(client.protocol(), &raw, &mut CountingSink::default())?;
            t.stream_decode.push(start.elapsed());
        }
        t.bytes = raw.len();
        t.rows = v.as_array().map_or(0, <[Value]>::len);
    }
    if let (Some(pid), Some(c0)) = (pid, cpu0) {
        t.daemon_cpu = docker::cpu_seconds(pid).map(|c1| (c1 - c0) / repeats as f64);
    }
    Ok(t)
}

/// Touches every cell, like a real sink would, without allocating.
#[derive(Default)]
struct CountingSink {
    ints: i64,
    bytes: usize,
}

impl RowSink for CountingSink {
    fn cell(&mut self, _: usize, cell: Cell<'_>) -> rtorrent_rpc::Result<()> {
        match cell {
            Cell::Int(i) => self.ints = self.ints.wrapping_add(i),
            Cell::Str(s) => self.bytes += s.len(),
        }
        Ok(())
    }

    fn end_row(&mut self, _: usize) -> rtorrent_rpc::Result<()> {
        Ok(())
    }
}

fn ms(d: Duration) -> String {
    format!("{:.1} ms", d.as_secs_f64() * 1e3)
}

fn timing_table(out: &mut String, timings: &[Timing]) -> std::fmt::Result {
    writeln!(
        out,
        "| Request | Rows | Response | Round trip (median) | Tree decode (median) | Streaming decode (median) | Daemon CPU / call |"
    )?;
    writeln!(out, "|---|---|---|---|---|---|---|")?;
    for t in timings {
        let stream = if t.stream_decode.is_empty() {
            "—".into()
        } else {
            ms(median(&t.stream_decode))
        };
        writeln!(
            out,
            "| {} | {} | {:.1} KiB | {} | {} | {stream} | {} |",
            t.label,
            t.rows,
            t.bytes as f64 / 1024.0,
            ms(median(&t.round_trip)),
            ms(median(&t.decode)),
            t.daemon_cpu
                .map_or("n/a".into(), |c| format!("{:.1} ms", c * 1e3))
        )?;
    }
    Ok(())
}

/// Field sets for S3: the T2 "slim" poll and the T3 "static" fetch from plan §3.3.
pub const SLIM_FIELDS: &[&str] = &[
    "d.hash=",
    "d.state=",
    "d.is_active=",
    "d.complete=",
    "d.down.rate=",
    "d.up.rate=",
    "d.completed_bytes=",
    "d.message=",
    "d.peers_accounted=",
    "d.is_hash_checking=",
];
pub const WIDE_FIELDS: &[&str] = &[
    "d.hash=",
    "d.state=",
    "d.is_active=",
    "d.complete=",
    "d.down.rate=",
    "d.up.rate=",
    "d.completed_bytes=",
    "d.message=",
    "d.peers_accounted=",
    "d.is_hash_checking=",
    "d.name=",
    "d.size_bytes=",
    "d.left_bytes=",
    "d.down.total=",
    "d.up.total=",
    "d.ratio=",
    "d.peers_complete=",
    "d.custom1=",
    "d.load_date=",
    "d.creation_date=",
    "d.directory=",
    "d.chunk_size=",
    "d.size_chunks=",
    "d.priority=",
    "d.timestamp.finished=",
];

/// S3: `d.multicall2` cost by field count and protocol, over the given client's transport.
pub async fn bench(client: &Client, repeats: usize) -> Result<String> {
    let mut timings = Vec::new();
    for proto in [Protocol::Xml, Protocol::Json] {
        let c = client.clone().with_protocol(proto);
        for (name, fields) in [("10 fields", SLIM_FIELDS), ("25 fields", WIDE_FIELDS)] {
            let mut params = vec![Value::from(""), Value::from("main")];
            params.extend(fields.iter().map(|f| Value::from(*f)));
            timings.push(
                measure(
                    &c,
                    format!("{proto:?} · {name}"),
                    "d.multicall2",
                    params,
                    repeats,
                )
                .await?,
            );
        }
    }
    let mut out = String::new();
    writeln!(out, "# S3 — `d.multicall2` cost\n")?;
    writeln!(
        out,
        "Endpoint `{}`, {} repeats per row. Decode is the current tree-based decoder (debug/release as built).\n",
        client.endpoint(),
        repeats
    )?;
    timing_table(&mut out, &timings)?;
    Ok(out)
}

/// The daemon-side filter for "has traffic or is hashing" (plan §3.3 tier T1).
pub const ACTIVE_FILTER: &str = "or={d.up.rate=,d.down.rate=,d.hashing=}";

/// S2: built-in views vs a custom daemon-side "active" view refreshed with `view.filter_all`.
pub async fn views(client: &Client, repeats: usize) -> Result<String> {
    const VIEW: &str = "rstorrent_active";
    // Re-adding an existing view faults; that's fine.
    let _ = client.call("view.add", vec!["".into(), VIEW.into()]).await;
    client
        // Over RPC the filter must use `cmd=` syntax; the `((cmd))` form from rtorrent.rc is
        // accepted but evaluates false for every download.
        .call(
            "view.filter",
            vec!["".into(), VIEW.into(), ACTIVE_FILTER.into()],
        )
        .await?;

    let fields = |view: &str| {
        let mut p = vec![Value::from(""), Value::from(view)];
        p.extend(SLIM_FIELDS.iter().map(|f| Value::from(*f)));
        p
    };
    let mut timings = Vec::new();
    for view in [
        "main", "started", "leeching", "seeding", "hashing", "active",
    ] {
        timings.push(
            measure(
                client,
                format!("`{view}`"),
                "d.multicall2",
                fields(view),
                repeats,
            )
            .await?,
        );
    }
    // Refresh + fetch in one round trip.
    let refresh_and_fetch = Value::Array(vec![
        Value::Struct(vec![
            ("methodName".into(), "view.filter_all".into()),
            ("params".into(), Value::Array(vec!["".into(), VIEW.into()])),
        ]),
        Value::Struct(vec![
            ("methodName".into(), "d.multicall2".into()),
            ("params".into(), Value::Array(fields(VIEW))),
        ]),
    ]);
    let xml = client.clone().with_protocol(Protocol::Xml);
    let mut t = measure(
        &xml,
        format!("`view.filter_all {VIEW}` + fetch"),
        "system.multicall",
        vec![refresh_and_fetch],
        repeats,
    )
    .await?;
    // Row count lives inside the multicall result; ask for it separately.
    t.rows = client
        .call("view.size", vec!["".into(), VIEW.into()])
        .await?
        .as_i64()
        .unwrap_or(0) as usize;
    timings.push(t);
    let filter_only = measure(
        &xml,
        "`view.filter_all` alone".into(),
        "view.filter_all",
        vec!["".into(), VIEW.into()],
        repeats,
    )
    .await?;
    timings.push(filter_only);

    let mut out = String::new();
    writeln!(out, "# S2 — finding active torrents\n")?;
    writeln!(
        out,
        "Custom view filter: `{ACTIVE_FILTER}`. Endpoint `{}`, {} repeats, protocol {:?} unless noted.\n",
        client.endpoint(),
        repeats,
        client.protocol()
    )?;
    timing_table(&mut out, &timings)?;
    Ok(out)
}
