//! The polling engine against the mock daemon (plan E2.2, E2.4, E2.6, E2.7).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use async_channel::Receiver;
use blackbird_core::engine::{ConnectionState, Detail, MoveData};
use blackbird_core::store::flag;
use blackbird_core::{
    Action, DetailTab, EngineConfig, EngineHandle, Event, InfoHash, Profile, Status, engine,
};
use blackbird_testkit::mock::{MockConfig, MockServer};

fn start(profile: Profile, config: EngineConfig) -> (EngineHandle, Receiver<Event>) {
    let (eng, handle, events) = engine(profile, None, config);
    std::thread::spawn(move || smol::block_on(eng.run()));
    (handle, events)
}

fn describe(ev: &Event) -> String {
    match ev {
        Event::Delta(d) => format!(
            "Delta +{} -{} ~{}",
            d.added.len(),
            d.removed.len(),
            d.changed.len()
        ),
        other => format!("{other:?}").chars().take(140).collect(),
    }
}

/// Wait for an event matching `pred`, failing after `secs` with the recent events.
#[track_caller]
fn wait_for(events: &Receiver<Event>, secs: u64, mut pred: impl FnMut(&Event) -> bool) -> Event {
    let deadline = Instant::now() + Duration::from_secs(secs);
    let mut recent = std::collections::VecDeque::new();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let ev = smol::block_on(async {
            futures_lite::future::or(async { events.recv().await.ok() }, async {
                async_io::Timer::after(left).await;
                None
            })
            .await
        });
        let Some(ev) = ev else {
            panic!(
                "timed out at {}; recent events:\n  {}",
                std::panic::Location::caller(),
                recent.iter().cloned().collect::<Vec<String>>().join("\n  ")
            );
        };
        {
            recent.push_back(describe(&ev));
            if recent.len() > 15 {
                recent.pop_front();
            }
        }
        if pred(&ev) {
            return ev;
        }
    }
}

fn fast() -> EngineConfig {
    EngineConfig {
        active_interval: Some(Duration::from_millis(200)),
        full_interval: Some(Duration::from_millis(500)),
        global_interval: Duration::from_millis(200),
        visible_interval: Duration::from_millis(200),
        detail_interval: Duration::from_millis(200),
        swarm_interval: Duration::from_secs(1),
        timeout: Duration::from_secs(2),
        ..Default::default()
    }
}

fn hash_of(h: &EngineHandle, pred: impl Fn(&blackbird_core::store::Hot) -> bool) -> InfoHash {
    let s = h.store.read().unwrap();
    let id = s
        .ids()
        .find(|id| pred(s.hot(*id)))
        .expect("a matching torrent");
    s.cold(id).hash
}

#[test]
fn syncs_everything_and_keeps_counts_consistent() {
    let mock = MockServer::start(MockConfig::default().with_torrents(2000)).unwrap();
    let (h, ev) = start(Profile::new("mock", mock.endpoint().to_string()), fast());
    wait_for(&ev, 10, |e| {
        matches!(e, Event::Connection(ConnectionState::Connected(_)))
    });
    wait_for(
        &ev,
        10,
        |e| matches!(e, Event::Delta(d) if d.added.len() == 2000),
    );
    // Statics and swarm arrive in the same first round.
    wait_for(&ev, 10, |_| {
        h.store.read().unwrap().needs_static().is_empty()
    });
    wait_for(&ev, 10, |e| matches!(e, Event::Stats(_)));
    let s = h.store.read().unwrap();
    assert_eq!(s.len(), 2000);
    assert_eq!(s.counts(), &s.recount());
    let named = s
        .ids()
        .filter(|id| {
            !s.cold(*id).name.starts_with(char::is_numeric) || s.cold(*id).name.len() != 40
        })
        .count();
    assert_eq!(named, 2000, "every torrent got its static fields");
    assert!(
        s.ids().any(|id| s.cold(id).swarm_seeds.is_some()),
        "swarm data applied"
    );
    for status in [
        Status::Seeding,
        Status::Downloading,
        Status::Paused,
        Status::Checking,
        Status::Errored,
    ] {
        assert!(s.counts().status(status) > 0, "no {status:?} torrents");
    }
}

#[test]
fn rates_flow_into_history_and_global_stats() {
    let mock = MockServer::start(MockConfig::default().with_torrents(500)).unwrap();
    let (h, ev) = start(Profile::new("mock", mock.endpoint().to_string()), fast());
    wait_for(
        &ev,
        10,
        |e| matches!(e, Event::Global(g) if g.down_rate > 0),
    );
    // A few one-second ticks.
    for _ in 0..3 {
        wait_for(&ev, 5, |e| matches!(e, Event::Stats(_)));
    }
    let hist = h.history.lock().unwrap();
    assert!(hist.global.len() >= 2 && hist.global.peak() > 0);
    assert!(hist.tracked() > 0, "active torrents get a series");
    let s = h.store.read().unwrap();
    assert_eq!(s.counts(), &s.recount());
    assert!(s.counts().down_rate > 0);
}

#[test]
fn commands_are_optimistic_and_reach_the_daemon() {
    let mock = MockServer::start(MockConfig::default().with_torrents(300)).unwrap();
    let (h, ev) = start(Profile::new("mock", mock.endpoint().to_string()), fast());
    wait_for(&ev, 10, |_| {
        h.store.read().unwrap().len() == 300 && h.store.read().unwrap().needs_static().is_empty()
    });

    let target = hash_of(&h, |hot| hot.status == Status::Downloading);
    let id = h.send(Action::Pause, vec![target]);
    // The optimistic Paused shows up before the daemon confirms.
    wait_for(&ev, 5, |e| matches!(e, Event::Delta(_)));
    wait_for(
        &ev,
        5,
        |e| matches!(e, Event::CommandDone { id: i, error: None } if *i == id),
    );
    {
        let sim = mock.sim();
        let t = sim.get(&target.to_string()).unwrap();
        assert!(!t.is_active);
        assert_eq!(
            t.custom.get("rstorrent.paused").map(String::as_str),
            Some("1"),
            "Blackbird tags its own pauses (F6)"
        );
    }
    wait_for(&ev, 5, |_| {
        let s = h.store.read().unwrap();
        let hot = s.hot(s.id(&target).unwrap());
        hot.status == Status::Paused
            && hot.has(flag::PAUSED_BY_US)
            && !hot.has(flag::EXTERNAL_PAUSE)
            && !hot.has(flag::OPTIMISTIC)
    });

    let id = h.send(Action::Start, vec![target]);
    wait_for(
        &ev,
        5,
        |e| matches!(e, Event::CommandDone { id: i, error: None } if *i == id),
    );
    assert!(
        mock.sim().get(&target.to_string()).unwrap().is_active,
        "paused torrents are resumed"
    );

    // Bulk category change over many torrents in one go.
    let all: Vec<InfoHash> = {
        let s = h.store.read().unwrap();
        s.ids().map(|id| s.cold(id).hash).collect()
    };
    let id = h.send(Action::SetCategory("Bulk".into()), all.clone());
    wait_for(
        &ev,
        10,
        |e| matches!(e, Event::CommandDone { id: i, error: None } if *i == id),
    );
    assert!(mock.sim().torrents.iter().all(|t| t.custom1 == "Bulk"));

    // Removal disappears after the follow-up full poll, and is logged.
    let id = h.send(Action::Remove, vec![target]);
    wait_for(
        &ev,
        5,
        |e| matches!(e, Event::CommandDone { id: i, error: None } if *i == id),
    );
    wait_for(
        &ev,
        5,
        |e| matches!(e, Event::Delta(d) if d.removed.iter().any(|(_, x)| *x == target)),
    );
    assert!(
        h.log
            .lock()
            .unwrap()
            .torrent(&target)
            .any(|e| e.message.contains("Removed"))
    );
}

#[test]
fn failed_commands_revert_and_report() {
    let mock = MockServer::start(MockConfig::default().with_torrents(50)).unwrap();
    let (h, ev) = start(
        Profile::new("mock", mock.endpoint().to_string()),
        EngineConfig {
            full_interval: Some(Duration::from_secs(60)),
            ..fast()
        },
    );
    wait_for(&ev, 10, |_| h.store.read().unwrap().len() == 50);
    let target = hash_of(&h, |hot| hot.status == Status::Seeding);
    // The daemon forgets it, but the store still has it (no full poll for a minute).
    mock.sim().remove(&target.to_string());
    let id = h.send(Action::Stop, vec![target]);
    let done = wait_for(
        &ev,
        5,
        |e| matches!(e, Event::CommandDone { id: i, .. } if *i == id),
    );
    let Event::CommandDone {
        error: Some(err), ..
    } = done
    else {
        panic!("expected a failure")
    };
    assert!(err.contains("1 of 1 failed"), "{err}");
    let s = h.store.read().unwrap();
    assert_eq!(
        s.hot(s.id(&target).unwrap()).status,
        Status::Seeding,
        "optimistic Stop was reverted"
    );
    assert!(
        h.log
            .lock()
            .unwrap()
            .torrent(&target)
            .any(|e| e.message.starts_with("Stop failed"))
    );
}

#[test]
fn polls_the_selected_tab() {
    let mock = MockServer::start(MockConfig::default().with_torrents(100)).unwrap();
    let (h, ev) = start(Profile::new("mock", mock.endpoint().to_string()), fast());
    wait_for(&ev, 10, |_| h.store.read().unwrap().len() == 100);
    let target = hash_of(&h, |hot| hot.status == Status::Downloading && hot.peers > 0);
    h.set_selected(Some(target), DetailTab::Peers);
    wait_for(
        &ev,
        5,
        |e| matches!(e, Event::Detail(Detail::Peers(x, p)) if *x == target && !p.is_empty()),
    );
    h.set_selected(Some(target), DetailTab::Trackers);
    wait_for(
        &ev,
        5,
        |e| matches!(e, Event::Detail(Detail::Trackers(x, t)) if *x == target && !t.is_empty()),
    );
    h.set_selected(Some(target), DetailTab::General);
    wait_for(
        &ev,
        5,
        |e| matches!(e, Event::Detail(Detail::General(g)) if g.hash == target && g.size_chunks > 0 && g.peers_max > 0),
    );
}

#[test]
fn detail_actions_reach_the_daemon() {
    use rtorrent_rpc::cmd::FilePriority;
    let mock = MockServer::start(MockConfig::default().with_torrents(100)).unwrap();
    let (h, ev) = start(Profile::new("mock", mock.endpoint().to_string()), fast());
    wait_for(&ev, 10, |_| h.store.read().unwrap().len() == 100);
    let target = hash_of(&h, |hot| hot.status == Status::Downloading && hot.peers > 1);
    let done = |id: u64| move |e: &Event| matches!(e, Event::CommandDone { id: i, error: None } if *i == id);

    let id = h.send(
        Action::FilePriorities(vec![(0, FilePriority::Skip)]),
        vec![target],
    );
    wait_for(&ev, 5, done(id));
    assert_eq!(
        mock.sim().get(&target.to_string()).unwrap().files[0].priority,
        0
    );

    let id = h.send(Action::EnableTrackers(vec![0], false), vec![target]);
    wait_for(&ev, 5, done(id));
    assert!(!mock.sim().get(&target.to_string()).unwrap().trackers[0].enabled);

    let id = h.send(
        Action::AddTrackers(vec![(
            1,
            "udp://tracker.example.invalid:6969/announce".into(),
        )]),
        vec![target],
    );
    wait_for(&ev, 5, done(id));
    assert!(
        mock.sim()
            .get(&target.to_string())
            .unwrap()
            .trackers
            .iter()
            .any(|t| t.url.starts_with("udp://tracker.example"))
    );
    let id = h.send(
        Action::AddTrackers(vec![(0, "javascript:alert(1)".into())]),
        vec![target],
    );
    let e = wait_for(
        &ev,
        5,
        |e| matches!(e, Event::CommandDone { id: i, .. } if *i == id),
    );
    assert!(
        matches!(e, Event::CommandDone { error: Some(_), .. }),
        "non-tracker URLs are refused"
    );

    // Banning a peer drops it from the Peers tab.
    h.set_selected(Some(target), DetailTab::Peers);
    let e = wait_for(
        &ev,
        5,
        |e| matches!(e, Event::Detail(Detail::Peers(x, p)) if *x == target && p.len() > 1),
    );
    let Event::Detail(Detail::Peers(_, peers)) = e else {
        unreachable!()
    };
    let victim = peers[0].id.clone();
    let id = h.send(Action::BanPeers(vec![victim.clone()]), vec![target]);
    wait_for(&ev, 5, done(id));
    wait_for(
        &ev,
        5,
        |e| matches!(e, Event::Detail(Detail::Peers(x, p)) if *x == target && p.iter().all(|p| p.id != victim)),
    );
}

#[test]
fn limits_and_daemon_settings() {
    use rtorrent_rpc::Value;
    let mock = MockServer::start(MockConfig::default().with_torrents(50)).unwrap();
    let (h, ev) = start(Profile::new("mock", mock.endpoint().to_string()), fast());
    wait_for(&ev, 10, |_| h.store.read().unwrap().len() == 50);
    let done = |id: u64| move |e: &Event| matches!(e, Event::CommandDone { id: i, error: None } if *i == id);

    // Global caps, then the Global event reflects them.
    let id = h.send(
        Action::SetGlobalLimits {
            down: 2 << 20,
            up: 512 << 10,
        },
        vec![],
    );
    wait_for(&ev, 5, done(id));
    wait_for(
        &ev,
        5,
        |e| matches!(e, Event::Global(g) if g.down_limit == 2 << 20 && g.up_limit == 512 << 10),
    );

    // Per-torrent limits on an active torrent: rtorrent refuses to re-throttle active
    // downloads, so the engine pauses around it and the torrent ends up active again.
    let target = hash_of(&h, |hot| hot.has(flag::ACTIVE));
    let id = h.send(
        Action::SetTorrentLimits {
            down_kib: 300,
            up_kib: 40,
        },
        vec![target],
    );
    wait_for(&ev, 5, done(id));
    {
        let sim = mock.sim();
        let t = sim.get(&target.to_string()).unwrap();
        assert_eq!(t.throttle_name, "rst_300_40");
        assert!(t.is_active, "resumed after the change");
        assert_eq!(sim.globals.throttles.get("rst_300_40"), Some(&(300, 40)));
    }
    wait_for(&ev, 5, |_| {
        let s = h.store.read().unwrap();
        s.id(&target)
            .is_some_and(|r| &*s.cold(r).throttle == "rst_300_40")
    });
    assert_eq!(
        blackbird_core::engine::parse_throttle_group("rst_300_40"),
        Some((300, 40))
    );
    // Clearing removes the group from the torrent.
    let id = h.send(
        Action::SetTorrentLimits {
            down_kib: 0,
            up_kib: 0,
        },
        vec![target],
    );
    wait_for(&ev, 5, done(id));
    assert_eq!(
        mock.sim().get(&target.to_string()).unwrap().throttle_name,
        ""
    );

    // Daemon settings: read, set, and a setter failure comes back as an error.
    let id = h.send(Action::ReadDaemon, vec![]);
    let e = wait_for(&ev, 5, |e| matches!(e, Event::Daemon(_)));
    let Event::Daemon(d) = e else { unreachable!() };
    assert_eq!(
        (d.port_range.as_str(), d.max_peers, d.dht.as_str()),
        ("51413-51413", 200, "auto")
    );
    wait_for(&ev, 5, done(id));
    let id = h.send(
        Action::SetDaemon(
            "throttle.max_peers.normal.set".into(),
            vec![Value::Int(120)],
        ),
        vec![],
    );
    wait_for(&ev, 5, done(id));
    assert_eq!(
        mock.sim().globals.settings["throttle.max_peers.normal"],
        Value::Int(120)
    );
    let id = h.send(
        Action::SetDaemon("dht.mode.set".into(), vec![Value::from("sideways")]),
        vec![],
    );
    let e = wait_for(
        &ev,
        5,
        |e| matches!(e, Event::CommandDone { id: i, .. } if *i == id),
    );
    assert!(matches!(e, Event::CommandDone { error: Some(_), .. }));

    // The seeding ratio group (E26.2): off until a client turns it on, then
    // on in the daemon and readable by any client; turning it on twice is fine.
    let id = h.send(Action::ReadDaemon, vec![]);
    let Event::Daemon(d) = wait_for(&ev, 5, |e| matches!(e, Event::Daemon(_))) else {
        unreachable!()
    };
    assert_eq!(
        (d.ratio_enabled, d.ratio_min, d.ratio_max, d.ratio_upload),
        (false, 200, 300, 20 << 20)
    );
    wait_for(&ev, 5, done(id));
    for on in [true, true, false, true] {
        let id = h.send(Action::SetSeedingRatio(on), vec![]);
        let e = wait_for(
            &ev,
            5,
            |e| matches!(e, Event::CommandDone { id: i, .. } if *i == id),
        );
        assert!(matches!(e, Event::CommandDone { error: None, .. }), "{e:?}");
        assert_eq!(mock.sim().globals.ratio_enabled, on);
    }
    let id = h.send(Action::ReadDaemon, vec![]);
    let Event::Daemon(d) = wait_for(&ev, 5, |e| matches!(e, Event::Daemon(_))) else {
        unreachable!()
    };
    assert!(d.ratio_enabled);
    assert_eq!(d.move_completed, "", "no rule installed yet");
    wait_for(&ev, 5, done(id));

    // Move on complete (E26.1): installs the rule, twice is fine, and reads back.
    for template in [
        "/downloads/completed/{label}",
        "/downloads/completed/{label}",
    ] {
        let id = h.send(Action::SetMoveTemplate(template.into()), vec![]);
        let e = wait_for(
            &ev,
            5,
            |e| matches!(e, Event::CommandDone { id: i, .. } if *i == id),
        );
        assert!(matches!(e, Event::CommandDone { error: None, .. }), "{e:?}");
    }
    {
        let sim = mock.sim();
        assert_eq!(
            sim.globals.methods.len(),
            rtorrent_rpc::move_rule::methods().len()
        );
        assert_eq!(sim.globals.handlers.len(), 2);
    }
    let id = h.send(Action::ReadDaemon, vec![]);
    let Event::Daemon(d) = wait_for(&ev, 5, |e| matches!(e, Event::Daemon(_))) else {
        unreachable!()
    };
    assert_eq!(d.move_completed, "/downloads/completed/{label}");
    wait_for(&ev, 5, done(id));
    let id = h.send(Action::SetMoveTemplate("relative/{label}".into()), vec![]);
    let e = wait_for(
        &ev,
        5,
        |e| matches!(e, Event::CommandDone { id: i, .. } if *i == id),
    );
    assert!(matches!(e, Event::CommandDone { error: Some(_), .. }));
}

#[test]
fn queue_limits_active_downloads() {
    use blackbird_core::queue::{QueueConfig, QueueMove};
    let mock = MockServer::start(MockConfig::default().with_torrents(60)).unwrap();
    let (h, ev) = start(Profile::new("mock", mock.endpoint().to_string()), fast());
    wait_for(&ev, 10, |_| h.store.read().unwrap().len() == 60);
    let running_downloads = |mock: &MockServer| {
        let sim = mock.sim();
        sim.torrents
            .iter()
            .filter(|t| {
                t.is_active
                    && t.state == 1
                    && !t.complete()
                    && t.custom
                        .get("rstorrent.forced")
                        .is_none_or(|f| f.is_empty())
            })
            .count()
    };
    assert!(
        running_downloads(&mock) > 2,
        "the fixture has several active downloads"
    );
    h.set_queue(Some(QueueConfig {
        max_downloads: 2,
        ..Default::default()
    }));
    wait_for(&ev, 10, |_| running_downloads(&mock) == 2);
    // Positions are dense 1..N on the daemon.
    {
        let sim = mock.sim();
        let mut pos: Vec<u32> = sim
            .torrents
            .iter()
            .filter_map(|t| t.custom.get("rstorrent.qpos")?.parse().ok())
            .collect();
        pos.sort_unstable();
        assert_eq!(pos, (1..=60).collect::<Vec<u32>>());
    }
    // The held torrents show as Queued.
    wait_for(&ev, 5, |_| {
        let s = h.store.read().unwrap();
        s.ids().any(|id| s.hot(id).status == Status::Queued)
    });
    let waiting = hash_of(&h, |hot| {
        hot.status == Status::Queued && !hot.has(flag::COMPLETE)
    });

    // Moving a waiting torrent to the top makes it run (and holds the lowest runner).
    let id = h.send(Action::QueueMove(QueueMove::Top), vec![waiting]);
    wait_for(
        &ev,
        5,
        |e| matches!(e, Event::CommandDone { id: i, error: None } if *i == id),
    );
    assert_eq!(
        mock.sim()
            .get(&waiting.to_string())
            .unwrap()
            .custom
            .get("rstorrent.qpos")
            .map(String::as_str),
        Some("1")
    );
    wait_for(&ev, 10, |_| {
        mock.sim().get(&waiting.to_string()).unwrap().is_active
    });
    // (Downloads finish in the mock too; the queue refills within a tick.)
    wait_for(&ev, 5, |_| running_downloads(&mock) == 2);

    // Force start bypasses the limit.
    let other = hash_of(&h, |hot| {
        hot.status == Status::Queued && !hot.has(flag::COMPLETE)
    });
    let id = h.send(Action::ForceStart(true), vec![other]);
    wait_for(
        &ev,
        5,
        |e| matches!(e, Event::CommandDone { id: i, error: None } if *i == id),
    );
    wait_for(&ev, 10, |_| {
        mock.sim().get(&other.to_string()).unwrap().is_active
    });
    std::thread::sleep(std::time::Duration::from_millis(1500));
    assert!(
        mock.sim().get(&other.to_string()).unwrap().is_active,
        "a forced torrent stays running"
    );
    wait_for(&ev, 5, |_| running_downloads(&mock) == 2);

    // Turning the queue off releases everything that was waiting.
    h.set_queue(None);
    wait_for(&ev, 10, |_| {
        mock.sim().torrents.iter().all(|t| {
            t.custom
                .get("rstorrent.queued")
                .is_none_or(|q| q.is_empty())
        })
    });
}

#[test]
fn queue_waits_for_the_other_engine_to_release_ownership() {
    use blackbird_core::queue::QueueConfig;
    use blackbird_core::{AddRequest, AddSource};
    let mock = MockServer::start(MockConfig::default().with_torrents(0)).unwrap();
    let url = mock.endpoint().to_string();
    let owner = || {
        mock.sim()
            .globals
            .variables
            .get("rstorrent.queue.owner")
            .and_then(|value| value.as_str())
            .unwrap_or_default()
            .to_owned()
    };
    let (first, events) = start(Profile::new("first", url.clone()), fast());
    first.set_queue(Some(QueueConfig {
        max_downloads: 1,
        ..Default::default()
    }));
    wait_for(&events, 5, |_| !owner().is_empty());
    let original_owner = owner();

    let (second, second_events) = start(Profile::new("second", url), fast());
    let mut hashes = Vec::new();
    for marker in ["C9", "CA"] {
        let hash = marker.repeat(20);
        hashes.push(hash.clone());
        let id = second.send(
            Action::Add(AddRequest {
                source: AddSource::Uri {
                    uri: format!("magnet:?xt=urn:btih:{hash}"),
                    hash: Some(hash.parse().unwrap()),
                },
                start: true,
                options: Vec::new(),
                priorities: Vec::new(),
            }),
            vec![],
        );
        wait_for(
            &second_events,
            5,
            |e| matches!(e, Event::CommandDone { id: i, error: None } if *i == id),
        );
    }
    let active = || {
        let sim = mock.sim();
        hashes
            .iter()
            .filter(|h| sim.get(h).is_some_and(|t| t.state == 1 && t.is_active))
            .count()
    };
    wait_for(&second_events, 5, |_| active() == 1);
    second.set_queue(Some(QueueConfig {
        max_downloads: 2,
        ..Default::default()
    }));
    wait_for(&second_events, 5, |e| matches!(e, Event::Stats(_)));
    assert_eq!(owner(), original_owner);
    assert_eq!(active(), 1);
    drop(first);
    wait_for(&second_events, 10, |_| {
        owner() != original_owner && active() == 2
    });
}

#[test]
fn reordering_a_thousand_takes_under_a_second() {
    use blackbird_core::queue::QueueMove;
    let mock = MockServer::start(MockConfig::default().with_torrents(1000)).unwrap();
    let (h, ev) = start(Profile::new("mock", mock.endpoint().to_string()), fast());
    wait_for(&ev, 20, |_| h.store.read().unwrap().len() == 1000);
    let all: Vec<InfoHash> = {
        let s = h.store.read().unwrap();
        s.ids().map(|id| s.cold(id).hash).collect()
    };
    // Every torrent gets a new position (none had one): 1,000 writes.
    let t0 = Instant::now();
    let id = h.send(Action::QueueMove(QueueMove::Top), all[500..].to_vec());
    wait_for(
        &ev,
        5,
        |e| matches!(e, Event::CommandDone { id: i, error: None } if *i == id),
    );
    let took = t0.elapsed();
    assert!(took < Duration::from_secs(1), "{took:?}");
    let sim = mock.sim();
    let pos = |h: &InfoHash| {
        sim.get(&h.to_string())
            .unwrap()
            .custom
            .get("rstorrent.qpos")
            .and_then(|p| p.parse::<u32>().ok())
            .unwrap()
    };
    assert!(
        all[500..].iter().all(|h| pos(h) <= 500),
        "the moved half holds positions 1..=500"
    );
    assert!(all[..500].iter().all(|h| pos(h) > 500));
}

#[test]
fn hidden_windows_poll_less() {
    let mock = MockServer::start(MockConfig::default().with_torrents(100)).unwrap();
    let (h, ev) = start(
        Profile::new("mock", mock.endpoint().to_string()),
        EngineConfig {
            hidden_interval: Duration::from_secs(2),
            ..fast()
        },
    );
    wait_for(&ev, 10, |_| h.store.read().unwrap().len() == 100);
    let measure = |secs: u64| {
        let before = mock.request_count();
        std::thread::sleep(Duration::from_secs(secs));
        mock.request_count() - before
    };
    let visible = measure(2);
    h.set_hidden(true);
    std::thread::sleep(Duration::from_millis(300));
    let hidden = measure(2);
    assert!(
        hidden * 3 < visible,
        "hidden {hidden} vs visible {visible} requests"
    );
}

/// E25.1: a server in the background polls a fraction as often, and catches up at once
/// when it comes back to the front.
#[test]
fn background_servers_poll_rarely_and_resync() {
    let mock = MockServer::start(MockConfig::default().with_torrents(100)).unwrap();
    let (h, ev) = start(
        Profile::new("mock", mock.endpoint().to_string()),
        EngineConfig {
            background_interval: Duration::from_secs(3),
            background_full_interval: Duration::from_secs(30),
            ..fast()
        },
    );
    wait_for(&ev, 10, |_| h.store.read().unwrap().len() == 100);
    let measure = |secs: u64| {
        let before = mock.request_count();
        std::thread::sleep(Duration::from_secs(secs));
        mock.request_count() - before
    };
    let front = measure(2);
    h.set_background(true);
    std::thread::sleep(Duration::from_millis(300));
    let back = measure(2);
    assert!(
        back * 5 < front,
        "background {back} vs front {front} requests"
    );
    // Back in front: a full poll follows straight away, not after the 30 s background one.
    let before = mock.request_count();
    h.set_background(false);
    std::thread::sleep(Duration::from_millis(400));
    assert!(
        mock.request_count() - before >= 2,
        "it polls again as soon as it is in front"
    );
}

#[test]
fn reconnects_and_resyncs_after_the_daemon_restarts() {
    let sock: PathBuf =
        std::env::temp_dir().join(format!("rstorrent-engine-{}.sock", std::process::id()));
    let cfg = |seed| MockConfig {
        torrents: 40,
        seed,
        tcp: None,
        unix: Some(sock.clone()),
        ..Default::default()
    };
    let mock = MockServer::start(cfg(1)).unwrap();
    let (h, ev) = start(
        Profile::new("mock", format!("unix://{}", sock.display())),
        fast(),
    );
    wait_for(&ev, 10, |_| h.store.read().unwrap().len() == 40);
    let old: Vec<InfoHash> = {
        let s = h.store.read().unwrap();
        s.ids().map(|id| s.cold(id).hash).collect()
    };
    drop(mock);
    wait_for(&ev, 10, |e| {
        matches!(e, Event::Connection(ConnectionState::Reconnecting { .. }))
    });
    // Data stays visible while disconnected.
    assert_eq!(h.store.read().unwrap().len(), 40);
    let _mock = MockServer::start(cfg(2)).unwrap();
    wait_for(&ev, 15, |e| {
        matches!(e, Event::Connection(ConnectionState::Connected(_)))
    });
    wait_for(
        &ev,
        10,
        |e| matches!(e, Event::Delta(d) if d.removed.len() == 40 && d.added.len() == 40),
    );
    let s = h.store.read().unwrap();
    assert!(
        old.iter().all(|x| s.id(x).is_none()),
        "old torrents dropped after resync"
    );
    assert_eq!(s.counts(), &s.recount());
    drop(s);
    assert!(
        h.log
            .lock()
            .unwrap()
            .global()
            .any(|e| e.message.starts_with("Connection lost"))
    );
}

#[test]
fn hung_daemons_time_out_into_reconnects() {
    let mock = MockServer::start(MockConfig {
        hang_rate: 1.0,
        ..Default::default()
    })
    .unwrap();
    let (_h, ev) = start(
        Profile {
            protocol: blackbird_core::ProtocolPreference::Xml,
            ..Profile::new("mock", mock.endpoint().to_string())
        },
        EngineConfig {
            timeout: Duration::from_millis(300),
            ..fast()
        },
    );
    let e = wait_for(&ev, 10, |e| {
        matches!(e, Event::Connection(ConnectionState::Reconnecting { .. }))
    });
    let Event::Connection(ConnectionState::Reconnecting { error, .. }) = e else {
        unreachable!()
    };
    assert!(error.contains("no answer"), "{error}");
}

#[test]
fn backs_off_when_rpc_is_over_budget() {
    // 60 ms per request with sub-second tiers keeps RPC busy well above a 5% budget.
    let mock = MockServer::start(MockConfig {
        latency: Duration::from_millis(60),
        ..MockConfig::default().with_torrents(50)
    })
    .unwrap();
    let (_h, ev) = start(
        Profile::new("mock", mock.endpoint().to_string()),
        EngineConfig {
            busy_budget: 0.05,
            ..fast()
        },
    );
    let e = wait_for(
        &ev,
        20,
        |e| matches!(e, Event::Stats(s) if s.backoff_level >= 1),
    );
    let Event::Stats(s) = e else { unreachable!() };
    assert!(s.busy > 0.05, "{s:?}");
    assert_eq!(
        s.full_interval,
        Duration::from_millis(1000),
        "Full doubles at level 1"
    );
}

fn fixture_torrent(seed: u64) -> (Vec<u8>, blackbird_core::torrent::TorrentInfo) {
    let dir = tempfile::tempdir().unwrap();
    let m = blackbird_testkit::fixtures::generate(&blackbird_testkit::fixtures::GenConfig {
        count: 8,
        seed,
        out: dir.path().into(),
        max_pieces: 2,
    })
    .unwrap();
    // A multi-file one exercises per-file priorities.
    let e = m
        .torrents
        .iter()
        .find(|e| e.files > 1)
        .unwrap_or(&m.torrents[0]);
    let bytes = std::fs::read(dir.path().join(&e.file)).unwrap();
    let info = blackbird_core::torrent::TorrentInfo::parse(&bytes).unwrap();
    (bytes, info)
}

#[test]
fn adds_torrents_with_options_and_refuses_duplicates() {
    use blackbird_core::{AddRequest, AddSource};
    use rtorrent_rpc::cmd::{FilePriority, LoadOption};
    let mock = MockServer::start(MockConfig::default().with_torrents(5)).unwrap();
    let (h, ev) = start(Profile::new("mock", mock.endpoint().to_string()), fast());
    wait_for(&ev, 10, |_| h.store.read().unwrap().len() == 5);
    let (bytes, info) = fixture_torrent(11);
    let mut priorities = vec![FilePriority::Normal; info.files.len()];
    priorities[0] = FilePriority::Skip;
    let req = AddRequest {
        source: AddSource::Torrent {
            bytes: bytes.clone(),
            hash: info.hash,
        },
        start: false,
        options: vec![
            LoadOption::Directory("/data/new".into()),
            LoadOption::Label("Media".into()),
        ],
        priorities: priorities.clone(),
    };
    let id = h.send(Action::Add(req.clone()), vec![]);
    wait_for(
        &ev,
        5,
        |e| matches!(e, Event::CommandDone { id: i, error: None } if *i == id),
    );
    {
        let sim = mock.sim();
        let t = sim
            .get(&info.hash.to_string())
            .expect("added to the daemon");
        assert_eq!(
            (t.directory.clone(), t.custom1.as_str(), t.state),
            (
                expected_dir("/data/new", &t.name, t.files.len()),
                "Media",
                0
            )
        );
        assert_eq!(t.files[0].priority, 0, "file priorities applied");
    }
    // It shows up after the follow-up full poll, and a second add is refused.
    wait_for(&ev, 5, |_| h.store.read().unwrap().id(&info.hash).is_some());
    let id = h.send(Action::Add(req), vec![]);
    let e = wait_for(
        &ev,
        5,
        |e| matches!(e, Event::CommandDone { id: i, .. } if *i == id),
    );
    assert!(matches!(e, Event::CommandDone { error: Some(m), .. } if m == "Already added"));

    // Magnets go through load.start.
    let magnet = "magnet:?xt=urn:btih:89abcdef0123456789abcdef0123456789abcdef&dn=fresh";
    let m = blackbird_core::torrent::Magnet::parse(magnet).unwrap();
    let id = h.send(
        Action::Add(AddRequest {
            source: AddSource::Uri {
                uri: magnet.into(),
                hash: Some(m.hash),
            },
            start: true,
            options: vec![],
            priorities: vec![],
        }),
        vec![],
    );
    wait_for(
        &ev,
        5,
        |e| matches!(e, Event::CommandDone { id: i, error: None } if *i == id),
    );
    assert_eq!(mock.sim().get(&m.hash.to_string()).unwrap().name, "fresh");
}

#[test]
fn moves_and_deletes_are_guarded() {
    let mock = MockServer::start(MockConfig::default().with_torrents(20)).unwrap();
    let (h, ev) = start(Profile::new("mock", mock.endpoint().to_string()), fast());
    wait_for(&ev, 10, |_| h.store.read().unwrap().len() == 20);
    let target = hash_of(&h, |hot| hot.status == Status::Seeding);
    let id = h.send(
        Action::SetDirectory {
            dir: "/mnt/elsewhere".into(),
            exact: false,
        },
        vec![target],
    );
    wait_for(
        &ev,
        5,
        |e| matches!(e, Event::CommandDone { id: i, error: None } if *i == id),
    );
    {
        let sim = mock.sim();
        let t = sim.get(&target.to_string()).unwrap();
        assert_eq!(
            t.directory,
            expected_dir("/mnt/elsewhere", &t.name, t.files.len())
        );
        assert_eq!(t.state, 1, "a running torrent is restarted after the move");
    }
    for bad in ["/", "relative/path", "/mnt/../etc", "/home"] {
        let id = h.send(Action::DeleteRemote(vec![bad.into()]), vec![]);
        let e = wait_for(
            &ev,
            5,
            |e| matches!(e, Event::CommandDone { id: i, .. } if *i == id),
        );
        assert!(
            matches!(e, Event::CommandDone { error: Some(_), .. }),
            "{bad} must be refused"
        );
    }
    assert!(
        mock.sim().executed.is_empty(),
        "nothing unsafe reached the daemon"
    );
    let id = h.send(
        Action::DeleteRemote(vec!["/mnt/tank/old torrent".into()]),
        vec![],
    );
    wait_for(
        &ev,
        5,
        |e| matches!(e, Event::CommandDone { id: i, error: None } if *i == id),
    );
    let id = h.send(
        Action::MoveRemote {
            from: "/mnt/a/x".into(),
            to_dir: "/mnt/b".into(),
        },
        vec![],
    );
    wait_for(
        &ev,
        5,
        |e| matches!(e, Event::CommandDone { id: i, error: None } if *i == id),
    );
    assert_eq!(
        mock.sim().executed,
        vec![
            vec!["rm", "-rf", "--", "/mnt/tank/old torrent"],
            vec!["mkdir", "-p", "--", "/mnt/b"],
            vec!["mv", "--", "/mnt/a/x", "/mnt/b"],
        ]
    );
}

#[test]
fn move_storage_moves_data_and_rolls_back() {
    let mock = MockServer::start(MockConfig::default().with_torrents(20)).unwrap();
    let (h, ev) = start(Profile::new("mock", mock.endpoint().to_string()), fast());
    wait_for(&ev, 10, |_| {
        let store = h.store.read().unwrap();
        store.len() == 20 && store.needs_static().is_empty()
    });
    let target = hash_of(&h, |hot| hot.status == Status::Seeding);
    let (old_dir, path) = {
        let store = h.store.read().unwrap();
        let r = store.id(&target).unwrap();
        let (hot, cold) = (store.hot(r), store.cold(r));
        let path = blackbird_core::paths::data_path(
            &cold.directory,
            &cold.name,
            hot.has(blackbird_core::store::flag::MULTI_FILE),
        )
        .unwrap();
        (cold.directory.to_string(), path)
    };
    let id = h.send(
        Action::Move {
            to_dir: "/mnt/new".into(),
            data: MoveData::Remote,
            recheck: true,
        },
        vec![target],
    );
    wait_for(
        &ev,
        5,
        |e| matches!(e, Event::CommandDone { id: i, error: None } if *i == id),
    );
    {
        let sim = mock.sim();
        let t = sim.get(&target.to_string()).unwrap();
        assert_eq!(
            t.directory,
            expected_dir("/mnt/new", &t.name, t.files.len())
        );
        assert_eq!(t.state, 1, "restarted after the move");
        assert_eq!(
            sim.executed,
            vec![
                vec!["mkdir", "-p", "--", "/mnt/new"],
                vec!["mv", "--", path.as_str(), "/mnt/new"]
            ]
        );
    }
    assert!(
        h.log
            .lock()
            .unwrap()
            .torrent(&target)
            .any(|e| e.message == "Moved to /mnt/new")
    );

    // A failing mv leaves the directory alone and restarts the torrent.
    mock.sim().executed.clear();
    let other = hash_of(&h, |hot| hot.status == Status::Seeding && hot.size > 0);
    let before = mock
        .sim()
        .get(&other.to_string())
        .unwrap()
        .directory
        .clone();
    let id = h.send(
        Action::Move {
            to_dir: "/mnt/denied".into(),
            data: MoveData::Remote,
            recheck: false,
        },
        vec![other],
    );
    let e = wait_for(
        &ev,
        5,
        |e| matches!(e, Event::CommandDone { id: i, .. } if *i == id),
    );
    assert!(
        matches!(&e, Event::CommandDone { error: Some(m), .. } if m.starts_with("Move failed")),
        "{e:?}"
    );
    let sim = mock.sim();
    let t = sim.get(&other.to_string()).unwrap();
    assert_eq!(t.directory, before, "original directory kept");
    assert_eq!(t.state, 1);
    let _ = old_dir;
}

#[test]
fn local_moves_rename_and_refuse_overwrites() {
    let tmp = std::env::temp_dir().join(format!("rstorrent-move-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("a/Show/sub")).unwrap();
    std::fs::write(tmp.join("a/Show/sub/e1.mkv"), b"x").unwrap();
    let dest = blackbird_core::paths::move_local(&tmp.join("a/Show"), &tmp.join("b/c")).unwrap();
    assert_eq!(dest, tmp.join("b/c/Show"));
    assert!(tmp.join("b/c/Show/sub/e1.mkv").exists() && !tmp.join("a/Show").exists());
    std::fs::create_dir_all(tmp.join("a/Show")).unwrap();
    assert!(
        blackbird_core::paths::move_local(&tmp.join("a/Show"), &tmp.join("b/c")).is_err(),
        "no overwrite"
    );
    std::fs::remove_dir_all(&tmp).unwrap();
}

/// Where `d.directory.set dir` leaves a torrent (multi-file torrents get their own folder).
fn expected_dir(dir: &str, name: &str, files: usize) -> String {
    if files > 1 {
        format!("{dir}/{name}")
    } else {
        dir.to_owned()
    }
}

#[test]
fn transfer_scheduler_holds_downloads_and_releases_only_its_own() {
    use blackbird_core::transfer_schedule::{Mode, TransferSchedule};
    let mock = MockServer::start(MockConfig::default().with_torrents(30)).unwrap();
    let (handle, events) = start(
        Profile::new("schedule", mock.endpoint().to_string()),
        fast(),
    );
    wait_for(&events, 10, |_| handle.store.read().unwrap().len() == 30);
    let download = hash_of(&handle, |row| {
        row.has(flag::ACTIVE) && !row.has(flag::COMPLETE)
    });
    let seed = hash_of(&handle, |row| {
        row.has(flag::ACTIVE) && row.has(flag::COMPLETE)
    });
    let state = |hash: InfoHash| {
        let store = handle.store.read().unwrap();
        store.hot(store.id(&hash).unwrap()).has(flag::STARTED)
    };
    let mode = |mode| {
        let mut schedule = TransferSchedule {
            enabled: true,
            ..TransferSchedule::default()
        };
        schedule.hours.fill(mode);
        handle.set_transfer_schedule(Some(schedule));
    };
    mode(Mode::Seed);
    wait_for(&events, 10, |_| !state(download));
    assert!(state(seed), "seeding-only leaves existing seeds running");
    mode(Mode::Pause);
    wait_for(&events, 10, |_| !state(seed));
    let id = handle.send(Action::Stop, vec![download]);
    wait_for(
        &events,
        10,
        |e| matches!(e, Event::CommandDone { id: done, error: None } if *done == id),
    );
    mode(Mode::Normal);
    wait_for(&events, 10, |_| state(seed));
    assert!(
        !state(download),
        "a manual stop cancels the schedule's hold"
    );
}

#[test]
fn support_probe_reads_the_registered_hooks_without_installing_them() {
    let mock = MockServer::start(MockConfig::default().with_torrents(0)).unwrap();
    let profile = Profile::new("support-test", mock.endpoint().to_string());
    let (engine, handle, events) = engine(profile, None, fast());
    handle.enable_support_events();
    std::thread::spawn(move || smol::block_on(engine.run()));
    wait_for(
        &events,
        5,
        |event| matches!(event, Event::SupportLog { entry, daemon: false } if entry.message.starts_with("Connected to rtorrent")),
    );
    let check = |count| {
        let id = handle.send(Action::InspectSupportHooks, vec![]);
        wait_for(
            &events,
            5,
            |event| matches!(event, Event::SupportHooks { id: answer, count: Some(found) } if *answer == id && *found == count),
        );
    };
    check(0);
    check(0);
    let id = handle.send(Action::SetMoveTemplate("/downloads/final".into()), vec![]);
    wait_for(
        &events,
        5,
        |event| matches!(event, Event::CommandDone { id: done, error: None } if *done == id),
    );
    check(2);
}

#[test]
fn desktop_activity_reads_counters_and_primary_trackers() {
    let mock = MockServer::start(MockConfig::default().with_torrents(6)).unwrap();
    let (engine, handle, events) = engine(
        Profile::new("activity", mock.endpoint().to_string()),
        None,
        fast(),
    );
    handle.enable_activity();
    std::thread::spawn(move || smol::block_on(engine.run()));
    let event = wait_for(
        &events,
        10,
        |e| matches!(e,Event::Activity(sample) if sample.torrents.as_ref().is_some_and(|rows| rows.len()==6)),
    );
    let Event::Activity(sample) = event else {
        panic!("activity event expected")
    };
    assert!(
        sample.global.is_some(),
        "transport failure must not fabricate global totals"
    );
    assert!(
        sample.process.starts_with("instance:"),
        "expected a volatile daemon marker, got {}",
        sample.process
    );
    assert!(
        sample
            .torrents
            .unwrap()
            .iter()
            .all(|row| !row.tracker.contains("://") && !row.tracker.contains('?'))
    );
}
