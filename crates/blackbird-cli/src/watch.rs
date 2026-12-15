//! `blackbird-cli watch`: the M2 engine end to end, with the numbers NFR-6/7 care about.

use std::time::{Duration, Instant};

use anyhow::Result;
use blackbird_core::engine::ConnectionState;
use blackbird_core::{EngineConfig, Event, Status, engine};

use crate::{ConnArgs, password_for, resolve_profile};
use blackbird_core::format::rate;

/// User + system CPU seconds used by this process so far (Linux).
fn cpu_seconds() -> Option<f64> {
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    let rest = &stat[stat.rfind(')')? + 2..];
    let f: Vec<&str> = rest.split_whitespace().collect();
    Some((f.get(11)?.parse::<f64>().ok()? + f.get(12)?.parse::<f64>().ok()?) / 100.0)
}

pub async fn run(conn: &ConnArgs, duration: Option<Duration>, quiet: bool) -> Result<()> {
    let profile = resolve_profile(conn)?;
    let password = password_for(conn, &profile);
    let config = EngineConfig {
        timeout: Duration::from_secs(conn.timeout),
        ..Default::default()
    };
    let (eng, handle, events) = engine(profile, password, config);
    std::thread::spawn(move || smol::block_on(eng.run()));

    let start = Instant::now();
    let cpu0 = cpu_seconds();
    let mut synced_at: Option<Instant> = None;
    let mut cpu_synced = None;
    let (mut added, mut removed, mut changed, mut transitions) = (0usize, 0usize, 0usize, 0usize);
    let mut busy_samples: Vec<f64> = Vec::new();
    let mut last = (0usize, 0usize);
    loop {
        let left = duration.map(|d| d.saturating_sub(start.elapsed()));
        if left.is_some_and(|l| l.is_zero()) {
            break;
        }
        let ev = futures_lite::future::or(async { events.recv().await.ok() }, async {
            async_io::Timer::after(left.unwrap_or(Duration::from_secs(3600))).await;
            None
        })
        .await;
        let Some(ev) = ev else { break };
        match ev {
            Event::Connection(ConnectionState::Connected(r)) => {
                eprintln!(
                    "connected: rtorrent {} over {:?}, {} torrents",
                    r.client_version, r.protocol, r.torrents
                )
            }
            Event::Connection(ConnectionState::Reconnecting {
                attempt,
                retry_in,
                error,
            }) => {
                eprintln!("reconnecting (attempt {attempt}, in {retry_in:?}): {error}")
            }
            Event::Connection(ConnectionState::Connecting) => {}
            Event::Delta(d) => {
                added += d.added.len();
                removed += d.removed.len();
                changed += d.changed.len();
                transitions += d.transitions.len();
                if synced_at.is_none()
                    && handle.store.read().unwrap().needs_static().is_empty()
                    && !d.added.is_empty()
                {
                    synced_at = Some(Instant::now());
                    cpu_synced = cpu_seconds();
                    eprintln!(
                        "initial sync: {} torrents in {:.0} ms",
                        handle.store.read().unwrap().len(),
                        start.elapsed().as_secs_f64() * 1e3
                    );
                }
            }
            Event::Stats(st) => {
                if synced_at.is_some() {
                    busy_samples.push(st.busy);
                }
                if !quiet {
                    let store = handle.store.read().unwrap();
                    let c = store.counts();
                    println!(
                        "{:>5.0}s  {:>6} torrents  {:>5} changed/s  down {:>11} up {:>11}  dl {} seed {} stalled {} paused {} err {}  rpc busy {:>4.1}%  T1 {:?} T2 {:?}{}",
                        start.elapsed().as_secs_f64(),
                        st.torrents,
                        changed - last.0,
                        rate(c.down_rate),
                        rate(c.up_rate),
                        c.status(Status::Downloading),
                        c.status(Status::Seeding),
                        c.status(Status::Stalled),
                        c.status(Status::Paused),
                        c.status(Status::Errored),
                        st.busy * 100.0,
                        st.active_interval,
                        st.full_interval,
                        if st.backoff_level > 0 {
                            format!("  backoff {}", st.backoff_level)
                        } else {
                            String::new()
                        },
                    );
                    last = (changed, added);
                }
            }
            Event::Global(_)
            | Event::Detail(_)
            | Event::CommandDone { .. }
            | Event::Daemon(_)
            | Event::Activity(_)
            | Event::SupportLog { .. }
            | Event::SupportHooks { .. } => {}
        }
    }
    let wall = start.elapsed().as_secs_f64();
    let steady = synced_at.map(|t| t.elapsed().as_secs_f64()).unwrap_or(0.0);
    let cpu_total = match (cpu0, cpu_seconds()) {
        (Some(a), Some(b)) => b - a,
        _ => f64::NAN,
    };
    let cpu_steady = match (cpu_synced, cpu_seconds()) {
        (Some(a), Some(b)) if steady > 0.0 => (b - a) / steady * 100.0,
        _ => f64::NAN,
    };
    let busy_avg = busy_samples.iter().sum::<f64>() / busy_samples.len().max(1) as f64;
    let busy_max = busy_samples.iter().cloned().fold(0.0, f64::max);
    let store = handle.store.read().unwrap();
    println!("--- summary after {wall:.0} s ---");
    println!(
        "torrents {}; deltas: +{added} -{removed} ~{changed}, {transitions} status changes",
        store.len()
    );
    println!(
        "client CPU: {:.1}% of one core in steady state ({cpu_total:.2} s total); history tracks {} torrents",
        cpu_steady,
        handle.history.lock().unwrap().tracked()
    );
    println!(
        "daemon RPC busy: {:.1}% average, {:.1}% peak (budget 10%)",
        busy_avg * 100.0,
        busy_max * 100.0
    );
    println!(
        "counts match a full recount: {}",
        store.counts() == &store.recount()
    );
    Ok(())
}
