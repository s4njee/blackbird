//! Fault injection (plan E11.2): timeouts, malformed XML, partial responses, dropped
//! connections and a daemon restart mid-session. The engine must never panic, and each
//! case must reach the user as an error they can see.

use std::time::{Duration, Instant};

use async_channel::Receiver;
use rstorrent_core::engine::ConnectionState;
use rstorrent_core::{EngineConfig, EngineHandle, Event, Profile, engine};
use rstorrent_testkit::mock::{MockConfig, MockServer};

/// Start an engine on its own thread; the handle reports a panic when joined.
fn start(url: String) -> (EngineHandle, Receiver<Event>, std::thread::JoinHandle<()>) {
    let config = EngineConfig {
        active_interval: Some(Duration::from_millis(200)),
        full_interval: Some(Duration::from_millis(400)),
        global_interval: Duration::from_millis(200),
        visible_interval: Duration::from_millis(200),
        timeout: Duration::from_millis(500),
        reconnect_max: Duration::from_millis(500),
        ..Default::default()
    };
    let (eng, handle, events) = engine(Profile::new("faulty", url), None, config);
    let thread = std::thread::spawn(move || smol::block_on(eng.run()));
    (handle, events, thread)
}

#[track_caller]
fn wait_for(events: &Receiver<Event>, secs: u64, mut pred: impl FnMut(&Event) -> bool) -> Event {
    let deadline = Instant::now() + Duration::from_secs(secs);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let ev = smol::block_on(futures_lite::future::or(
            async { events.recv().await.ok() },
            async {
                async_io::Timer::after(left).await;
                None
            },
        ));
        match ev {
            Some(ev) if pred(&ev) => return ev,
            Some(_) => {}
            None => panic!("timed out at {}", std::panic::Location::caller()),
        }
    }
}

/// Stop the engine and make sure it didn't panic.
fn finish(handle: EngineHandle, events: Receiver<Event>, thread: std::thread::JoinHandle<()>) {
    drop(handle);
    drop(events);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !thread.is_finished() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    if thread.is_finished() {
        assert!(thread.join().is_ok(), "the engine panicked");
    }
}

/// With every request failing one way, connecting fails with a readable reason.
fn fails_visibly(cfg: MockConfig, expect: &[&str]) {
    let mock = MockServer::start(cfg).unwrap();
    let (h, ev, thread) = start(mock.endpoint().to_string());
    let e = wait_for(&ev, 10, |e| {
        matches!(e, Event::Connection(ConnectionState::Reconnecting { .. }))
    });
    let Event::Connection(ConnectionState::Reconnecting { error, .. }) = e else {
        unreachable!()
    };
    let lower = error.to_lowercase();
    assert!(
        expect.iter().any(|w| lower.contains(w)),
        "unhelpful error: {error:?}"
    );
    finish(h, ev, thread);
}

#[test]
fn timeouts_are_reported() {
    fails_visibly(
        MockConfig {
            hang_rate: 1.0,
            ..MockConfig::default()
        },
        &["no answer", "timed out"],
    );
}

#[test]
fn malformed_xml_is_reported() {
    fails_visibly(
        MockConfig {
            garbage_rate: 1.0,
            ..MockConfig::default()
        },
        &["xml", "unexpected", "end of", "not rtorrent"],
    );
}

#[test]
fn partial_responses_are_reported() {
    fails_visibly(
        MockConfig {
            truncate_rate: 1.0,
            ..MockConfig::default()
        },
        &["cut off", "stopped mid-response"],
    );
}

#[test]
fn dropped_connections_are_reported() {
    fails_visibly(
        MockConfig {
            drop_rate: 1.0,
            ..MockConfig::default()
        },
        &["closed without a response", "reset"],
    );
}

/// Intermittent faults: the engine keeps going and the store fills up anyway.
#[test]
fn intermittent_faults_are_survived() {
    let cfg = MockConfig {
        garbage_rate: 0.05,
        truncate_rate: 0.05,
        drop_rate: 0.05,
        ..MockConfig::default().with_torrents(200)
    };
    let mock = MockServer::start(cfg).unwrap();
    let (h, ev, thread) = start(mock.endpoint().to_string());
    wait_for(&ev, 30, |_| h.store.read().unwrap().len() == 200);
    finish(h, ev, thread);
}

/// The daemon goes away mid-session and comes back on the same port.
#[test]
fn daemon_restart_reconnects() {
    let mock = MockServer::start(MockConfig::default().with_torrents(50)).unwrap();
    let url = mock.endpoint().to_string();
    let addr = url
        .trim_start_matches("scgi://")
        .parse::<std::net::SocketAddr>()
        .unwrap();
    let (h, ev, thread) = start(url);
    wait_for(&ev, 10, |e| {
        matches!(e, Event::Connection(ConnectionState::Connected(_)))
    });
    wait_for(&ev, 10, |_| h.store.read().unwrap().len() == 50);
    drop(mock);
    let e = wait_for(&ev, 10, |e| {
        matches!(e, Event::Connection(ConnectionState::Reconnecting { .. }))
    });
    assert!(
        matches!(e, Event::Connection(ConnectionState::Reconnecting { error, .. }) if !error.is_empty())
    );
    let _back = MockServer::start(MockConfig {
        tcp: Some(addr),
        ..MockConfig::default().with_torrents(50)
    })
    .unwrap();
    wait_for(&ev, 15, |e| {
        matches!(e, Event::Connection(ConnectionState::Connected(_)))
    });
    finish(h, ev, thread);
}
