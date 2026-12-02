//! End-to-end tests of the mock daemon through the real `rtorrent-rpc` client.

use std::time::{Duration, Instant};

use rstorrent_testkit::fixtures::{self, GenConfig};
use rstorrent_testkit::mock::{MockConfig, MockServer};
use rtorrent_rpc::{Call, Client, Error, Protocol, Value};

fn s(v: &str) -> Value {
    Value::from(v)
}

fn rows(v: Value) -> Vec<Vec<Value>> {
    v.into_array()
        .unwrap()
        .into_iter()
        .map(|r| r.into_array().unwrap())
        .collect()
}

#[test]
fn multicall2_over_every_transport_and_protocol() {
    let mock = MockServer::start(MockConfig::default().with_torrents(1000)).unwrap();
    let endpoints = [mock.tcp_endpoint().unwrap(), mock.unix_endpoint().unwrap()];
    smol::block_on(async {
        for ep in endpoints {
            for proto in [Protocol::Xml, Protocol::Json] {
                let c = Client::new(ep.clone()).with_protocol(proto);
                let r = c
                    .call(
                        "d.multicall2",
                        vec![
                            s(""),
                            s("main"),
                            s("d.hash="),
                            s("d.name="),
                            s("d.size_bytes="),
                        ],
                    )
                    .await
                    .unwrap();
                let r = rows(r);
                assert_eq!(r.len(), 1000, "{ep} {proto:?}");
                assert_eq!(r[0][0].as_str().unwrap().len(), 40);
                assert!(r[0][2].as_i64().is_some());
            }
        }
    });
}

#[test]
fn detects_json_rpc() {
    let mock = MockServer::start(MockConfig::default()).unwrap();
    let proto = smol::block_on(Client::new(mock.endpoint()).detect_protocol()).unwrap();
    assert_eq!(proto, Protocol::Json);
}

#[test]
fn multicall_reports_per_call_faults() {
    let mock = MockServer::start(MockConfig::default()).unwrap();
    let hash = mock.sim().torrents[0].hash.clone();
    smol::block_on(async {
        for proto in [Protocol::Xml, Protocol::Json] {
            let c = Client::new(mock.endpoint()).with_protocol(proto);
            let out = c
                .multicall(&[
                    Call::new("d.name", vec![s(&hash)]),
                    Call::new(
                        "d.name",
                        vec![s("0000000000000000000000000000000000000000")],
                    ),
                    Call::new("no.such.method", vec![]),
                ])
                .await
                .unwrap();
            // Codes as rtorrent 0.15.7 reports them (checked in the integration suite).
            let (bad_hash, no_method) = match proto {
                Protocol::Xml => (-500, -506),
                Protocol::Json => (-32602, -32601),
            };
            assert!(out[0].is_ok(), "{proto:?}");
            assert!(
                matches!(&out[1], Err(Error::Fault { code, .. }) if *code == bad_hash),
                "{:?}",
                out[1]
            );
            assert!(
                matches!(&out[2], Err(Error::Fault { code, .. }) if *code == no_method),
                "{:?}",
                out[2]
            );
        }
    });
}

#[test]
fn views_filter_like_rtorrent() {
    let mock = MockServer::start(MockConfig::default().with_torrents(2000)).unwrap();
    let c = Client::new(mock.endpoint());
    smol::block_on(async {
        let count = |view: &'static str| {
            let c = c.clone();
            async move {
                rows(
                    c.call(
                        "d.multicall2",
                        vec![s(""), s(view), s("d.state="), s("d.complete=")],
                    )
                    .await
                    .unwrap(),
                )
            }
        };
        let main = count("main").await.len();
        let started = count("started").await;
        let stopped = count("stopped").await;
        assert_eq!(started.len() + stopped.len(), main);
        assert!(started.iter().all(|r| r[0] == Value::Int(1)));
        assert!(count("seeding").await.iter().all(|r| r[1] == Value::Int(1)));
        assert!(!count("hashing").await.is_empty());
        assert!(
            count("active").await.len() < started.len(),
            "paused downloads are not in `active`"
        );
        assert!(
            c.call("d.multicall2", vec![s(""), s("nope"), s("d.hash=")])
                .await
                .is_err()
        );
    });
}

#[test]
fn load_raw_then_control_then_erase() {
    let dir = tempfile::tempdir().unwrap();
    let m = fixtures::generate(&GenConfig {
        count: 1,
        seed: 1,
        out: dir.path().into(),
        max_pieces: 2,
    })
    .unwrap();
    let e = &m.torrents[0];
    let bytes = std::fs::read(dir.path().join(&e.file)).unwrap();
    let mock = MockServer::start(MockConfig::default().with_torrents(0)).unwrap();
    let c = Client::new(mock.endpoint());
    smol::block_on(async {
        c.call(
            "load.raw_start",
            vec![
                s(""),
                Value::base64(bytes),
                s("d.directory.set=/x/y"),
                s("d.custom1.set=Media"),
                s("d.custom.set=addtime,42"),
            ],
        )
        .await
        .unwrap();
        let h = s(&e.hash);
        assert_eq!(c.call("d.name", vec![h.clone()]).await.unwrap(), s(&e.name));
        assert_eq!(
            c.call("d.directory", vec![h.clone()]).await.unwrap(),
            s("/x/y")
        );
        assert_eq!(
            c.call("d.custom1", vec![h.clone()]).await.unwrap(),
            s("Media")
        );
        assert_eq!(
            c.call("d.custom", vec![h.clone(), s("addtime")])
                .await
                .unwrap(),
            s("42")
        );
        assert_eq!(
            c.call("d.state", vec![h.clone()]).await.unwrap(),
            Value::Int(1)
        );
        assert_eq!(
            c.call("d.size_bytes", vec![h.clone()]).await.unwrap(),
            Value::Int(e.size as i64)
        );

        c.call("d.pause", vec![h.clone()]).await.unwrap();
        assert_eq!(
            c.call("d.is_active", vec![h.clone()]).await.unwrap(),
            Value::Int(0)
        );
        c.call("d.erase", vec![h.clone()]).await.unwrap();
        assert!(c.call("d.name", vec![h]).await.is_err());

        c.call(
            "load.start",
            vec![
                s(""),
                s("magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=hello+world"),
            ],
        )
        .await
        .unwrap();
        let name = c
            .call(
                "d.name",
                vec![s("0123456789ABCDEF0123456789ABCDEF01234567")],
            )
            .await
            .unwrap();
        assert_eq!(name, s("hello world"));
    });
}

#[test]
fn sub_multicalls_and_globals() {
    let mock = MockServer::start(MockConfig::default().with_torrents(200)).unwrap();
    let hash = {
        let sim = mock.sim();
        sim.torrents
            .iter()
            .find(|t| t.is_active && t.peers_accounted > 0)
            .unwrap()
            .hash
            .clone()
    };
    let c = Client::new(mock.endpoint()).with_protocol(Protocol::Json);
    smol::block_on(async {
        let t = rows(
            c.call(
                "t.multicall",
                vec![s(&hash), s(""), s("t.url="), s("t.scrape_complete=")],
            )
            .await
            .unwrap(),
        );
        assert!(t[0][0].as_str().unwrap().contains("announce"));
        let p = rows(
            c.call(
                "p.multicall",
                vec![s(&hash), s(""), s("p.address="), s("p.client_version=")],
            )
            .await
            .unwrap(),
        );
        assert!(!p.is_empty());
        let f = rows(
            c.call(
                "f.multicall",
                vec![s(&hash), s(""), s("f.path="), s("f.priority=")],
            )
            .await
            .unwrap(),
        );
        assert!(!f.is_empty());
        c.call(
            "f.priority.set",
            vec![s(&format!("{hash}:f0")), Value::Int(2)],
        )
        .await
        .unwrap();
        let f = rows(
            c.call("f.multicall", vec![s(&hash), s(""), s("f.priority=")])
                .await
                .unwrap(),
        );
        assert_eq!(f[0][0], Value::Int(2));

        c.call(
            "throttle.global_down.max_rate.set",
            vec![s(""), Value::Int(1_048_576)],
        )
        .await
        .unwrap();
        assert_eq!(
            c.call("throttle.global_down.max_rate", vec![])
                .await
                .unwrap(),
            Value::Int(1_048_576)
        );
        let dht = c.call("dht.statistics", vec![]).await.unwrap();
        assert!(dht.get("nodes").and_then(Value::as_i64).unwrap() > 0);
    });
}

#[test]
fn progress_and_rates_evolve() {
    let mock = MockServer::start(MockConfig::default().with_torrents(500)).unwrap();
    let c = Client::new(mock.endpoint());
    smol::block_on(async {
        let total = |c: Client| async move {
            c.call("throttle.global_down.total", vec![])
                .await
                .unwrap()
                .as_i64()
                .unwrap()
        };
        let before = total(c.clone()).await;
        smol::Timer::after(Duration::from_millis(600)).await;
        let after = total(c.clone()).await;
        assert!(after > before, "{before} -> {after}");
    });
}

#[test]
fn injected_faults_drops_hangs_and_latency() {
    smol::block_on(async {
        let mock = MockServer::start(MockConfig {
            fault_rate: 1.0,
            ..Default::default()
        })
        .unwrap();
        let r = Client::new(mock.endpoint())
            .call("system.client_version", vec![])
            .await;
        assert!(matches!(r, Err(Error::Fault { code: -500, .. })), "{r:?}");

        let mock = MockServer::start(MockConfig {
            drop_rate: 1.0,
            ..Default::default()
        })
        .unwrap();
        let r = Client::new(mock.endpoint())
            .call("system.client_version", vec![])
            .await;
        assert!(matches!(r, Err(Error::Scgi(_))), "{r:?}");

        let mock = MockServer::start(MockConfig {
            hang_rate: 1.0,
            ..Default::default()
        })
        .unwrap();
        let c = Client::new(mock.endpoint()).with_timeout(Duration::from_millis(200));
        assert!(matches!(
            c.call("system.client_version", vec![]).await,
            Err(Error::Timeout(_))
        ));

        let mock = MockServer::start(MockConfig {
            latency: Duration::from_millis(150),
            ..Default::default()
        })
        .unwrap();
        let t = Instant::now();
        Client::new(mock.endpoint())
            .call("system.client_version", vec![])
            .await
            .unwrap();
        assert!(t.elapsed() >= Duration::from_millis(150));
    });
}

#[test]
fn serves_fifty_thousand_torrents() {
    let mock = MockServer::start(MockConfig::default().with_torrents(50_000)).unwrap();
    let fields = [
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
    smol::block_on(async {
        for proto in [Protocol::Xml, Protocol::Json] {
            let c = Client::new(mock.endpoint()).with_protocol(proto);
            let mut params = vec![s(""), s("main")];
            params.extend(fields.iter().map(|f| s(f)));
            let t = Instant::now();
            let r = rows(c.call("d.multicall2", params).await.unwrap());
            eprintln!(
                "50k x {} fields over {proto:?}: {:?}",
                fields.len(),
                t.elapsed()
            );
            assert_eq!(r.len(), 50_000);
        }
    });
}

#[test]
fn seeding_ratio_group_closes_torrents_once() {
    let mock = MockServer::start(MockConfig::default().with_torrents(200)).unwrap();
    let c = Client::new(mock.endpoint());
    smol::block_on(async {
        // Variables: insert once, then get and set; a second insert faults like rtorrent.
        c.call(
            "method.insert",
            vec![
                s(""),
                s("rstorrent.ratio.enabled"),
                s("value"),
                Value::Int(0),
            ],
        )
        .await
        .unwrap();
        assert!(
            c.call(
                "method.insert",
                vec![
                    s(""),
                    s("rstorrent.ratio.enabled"),
                    s("value"),
                    Value::Int(0)
                ]
            )
            .await
            .is_err()
        );
        c.call("rstorrent.ratio.enabled.set", vec![s(""), Value::Int(1)])
            .await
            .unwrap();
        assert_eq!(
            c.call("rstorrent.ratio.enabled", vec![s("")])
                .await
                .unwrap()
                .as_i64(),
            Some(1)
        );

        // Ratio 1.5 with no upload threshold and no maximum.
        for (key, value) in [("min", 150), ("max", 0), ("upload", 0)] {
            c.call(
                &format!("group2.seeding.ratio.{key}.set"),
                vec![s(""), Value::Int(value)],
            )
            .await
            .unwrap();
        }
        let fields = || {
            vec![
                s(""),
                s("main"),
                s("d.hash="),
                s("d.state="),
                s("d.complete="),
                s("d.ratio="),
                s("d.ignore_commands="),
                s("d.is_active="),
            ]
        };
        let before = rows(c.call("d.multicall2", fields()).await.unwrap());
        let over: Vec<String> = before
            .iter()
            .filter(|r| {
                r[1].as_i64() == Some(1)
                    && r[2].as_i64() == Some(1)
                    && r[5].as_i64() == Some(1)
                    && r[3].as_i64().unwrap() >= 1500
            })
            .map(|r| r[0].as_str().unwrap().to_owned())
            .collect();
        assert!(
            !over.is_empty(),
            "the generated swarm has seeding torrents over ratio 1.5"
        );
        c.call("group.seeding.ratio.enable", vec![s("")])
            .await
            .unwrap();
        smol::Timer::after(Duration::from_millis(1300)).await;
        let after = rows(c.call("d.multicall2", fields()).await.unwrap());
        for row in &after {
            let hash = row[0].as_str().unwrap();
            if over.iter().any(|h| h == hash) {
                assert_eq!(
                    (row[1].as_i64(), row[4].as_i64()),
                    (Some(0), Some(1)),
                    "{hash} closed and marked"
                );
            }
        }
        // Started again, a marked torrent stays started.
        c.call("d.start", vec![s(&over[0])]).await.unwrap();
        smol::Timer::after(Duration::from_millis(1300)).await;
        assert_eq!(
            c.call("d.state", vec![s(&over[0])]).await.unwrap().as_i64(),
            Some(1)
        );
        c.call("group.seeding.ratio.disable", vec![s("")])
            .await
            .unwrap();
    });
}
