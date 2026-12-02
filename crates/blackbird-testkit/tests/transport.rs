//! Client transports against the mock: HTTP(S) keep-alive, auth, chunked bodies, TLS
//! pinning, stale-connection retry, the concurrency limit and per-kind timeouts (plan E1.1,
//! E1.2).

use std::time::{Duration, Instant};

use blackbird_testkit::mock::{MockConfig, MockServer, TlsIdentity};
use rtorrent_rpc::tls::{self, Fingerprint};
use rtorrent_rpc::{Call, Client, Endpoint, Error, Protocol, Value};

fn http_mock(cfg: MockConfig) -> MockServer {
    MockServer::start(MockConfig {
        http: Some(([127, 0, 0, 1], 0).into()),
        tcp: None,
        ..cfg
    })
    .unwrap()
}

fn rows(c: &Client) -> impl std::future::Future<Output = Result<Value, Error>> + '_ {
    c.call(
        "d.multicall2",
        vec!["".into(), "main".into(), "d.hash=".into(), "d.name=".into()],
    )
}

#[test]
fn http_keep_alive_reuses_one_connection() {
    let mock = http_mock(MockConfig::default());
    let c = Client::new(mock.http_endpoint().unwrap());
    smol::block_on(async {
        for proto in [Protocol::Xml, Protocol::Json] {
            let c = c.clone().with_protocol(proto);
            for _ in 0..5 {
                assert_eq!(rows(&c).await.unwrap().as_array().unwrap().len(), 100);
            }
            let out = c
                .multicall(&[
                    Call::new("system.client_version", vec![]),
                    Call::new("nope", vec![]),
                ])
                .await
                .unwrap();
            assert!(out[0].is_ok() && out[1].is_err());
        }
    });
    assert_eq!(mock.request_count(), 12);
    assert_eq!(
        mock.connection_count(),
        1,
        "keep-alive should reuse the connection"
    );
}

#[test]
fn http_retries_once_when_the_server_dropped_an_idle_connection() {
    let mock = http_mock(MockConfig {
        http_requests_per_connection: Some(1),
        ..Default::default()
    });
    let c = Client::new(mock.http_endpoint().unwrap());
    smol::block_on(async {
        for _ in 0..4 {
            c.call("system.client_version", vec![]).await.unwrap();
        }
    });
    assert_eq!(mock.connection_count(), 4);
}

#[test]
fn http_chunked_bodies() {
    let mock = http_mock(MockConfig {
        http_chunked: true,
        torrents: 2000,
        ..Default::default()
    });
    let c = Client::new(mock.http_endpoint().unwrap());
    smol::block_on(async {
        assert_eq!(rows(&c).await.unwrap().as_array().unwrap().len(), 2000);
        assert_eq!(
            rows(&c.clone().with_protocol(Protocol::Json))
                .await
                .unwrap()
                .as_array()
                .unwrap()
                .len(),
            2000
        );
    });
    assert_eq!(mock.connection_count(), 1);
}

#[test]
fn http_basic_auth() {
    let mock = http_mock(MockConfig {
        http_auth: Some(("me".into(), "secret".into())),
        ..Default::default()
    });
    let ep = mock.http_endpoint().unwrap();
    smol::block_on(async {
        let anonymous = Client::new(ep.clone())
            .call("system.client_version", vec![])
            .await;
        assert!(
            matches!(anonymous, Err(Error::Status(401))),
            "{anonymous:?}"
        );
        let wrong = Client::builder(ep.clone()).basic_auth("me", "nope").build();
        assert!(matches!(
            wrong.call("system.client_version", vec![]).await,
            Err(Error::Status(401))
        ));
        let right = Client::builder(ep).basic_auth("me", "secret").build();
        assert_eq!(
            right.call("system.client_version", vec![]).await.unwrap(),
            Value::from("0.15.7")
        );
        assert_eq!(right.detect_protocol().await.unwrap(), Protocol::Json);
    });
}

#[test]
fn https_requires_trust_and_honours_a_pin() {
    let id = TlsIdentity::self_signed(&["localhost", "127.0.0.1"]);
    let expected = Fingerprint::of(&id.cert_der);
    let mock = http_mock(MockConfig {
        http_tls: Some(id),
        ..Default::default()
    });
    let ep = mock.http_endpoint().unwrap();
    let Endpoint::Http(url) = ep.clone() else {
        panic!()
    };
    smol::block_on(async {
        // A self-signed certificate isn't trusted by the system roots.
        let untrusted = Client::new(ep.clone())
            .call("system.client_version", vec![])
            .await;
        assert!(matches!(untrusted, Err(Error::Tls(_))), "{untrusted:?}");

        // "Accept this certificate": probe, show the fingerprint, pin it.
        let seen = tls::probe_fingerprint(&url.host, url.port).await.unwrap();
        assert_eq!(seen, expected);
        let pinned = Client::builder(ep.clone()).pin_certificate(seen).build();
        assert_eq!(
            pinned.call("system.client_version", vec![]).await.unwrap(),
            Value::from("0.15.7")
        );

        let wrong_pin = Client::builder(ep)
            .pin_certificate(Fingerprint([7; 32]))
            .build();
        let r = wrong_pin.call("system.client_version", vec![]).await;
        assert!(
            matches!(&r, Err(Error::Tls(m)) if m.contains("does not match")),
            "{r:?}"
        );
    });
}

#[test]
fn concurrency_limit_serialises_requests() {
    let mock = MockServer::start(MockConfig {
        latency: Duration::from_millis(150),
        ..Default::default()
    })
    .unwrap();
    let time = |concurrency: usize| {
        let c = Client::builder(mock.endpoint())
            .concurrency(concurrency)
            .build();
        smol::block_on(async {
            let start = Instant::now();
            let ex = smol::LocalExecutor::new();
            ex.run(async {
                let tasks: Vec<_> = (0..4)
                    .map(|_| {
                        let c = c.clone();
                        ex.spawn(async move { c.call("system.client_version", vec![]).await })
                    })
                    .collect();
                for t in tasks {
                    t.await.unwrap();
                }
            })
            .await;
            start.elapsed()
        })
    };
    let one = time(1);
    let four = time(4);
    assert!(
        one >= Duration::from_millis(600),
        "4 calls at concurrency 1 took {one:?}"
    );
    assert!(
        four < Duration::from_millis(450),
        "4 calls at concurrency 4 took {four:?}"
    );
}

#[test]
fn bulk_calls_get_the_longer_timeout() {
    let mock = MockServer::start(MockConfig {
        latency: Duration::from_millis(300),
        ..Default::default()
    })
    .unwrap();
    let c = Client::builder(mock.endpoint())
        .timeout(Duration::from_millis(100))
        .multicall_timeout(Duration::from_secs(2))
        .build();
    smol::block_on(async {
        assert!(matches!(
            c.call("system.client_version", vec![]).await,
            Err(Error::Timeout(_))
        ));
        rows(&c).await.unwrap();
        c.multicall(&[Call::new("system.client_version", vec![])])
            .await
            .unwrap();
    });
}

#[test]
fn binary_payloads_fall_back_to_xml_on_json_clients() {
    let dir = tempfile::tempdir().unwrap();
    let m = blackbird_testkit::fixtures::generate(&blackbird_testkit::fixtures::GenConfig {
        count: 1,
        seed: 3,
        out: dir.path().into(),
        max_pieces: 1,
    })
    .unwrap();
    let bytes = std::fs::read(dir.path().join(&m.torrents[0].file)).unwrap();
    let mock = MockServer::start(MockConfig::default().with_torrents(0)).unwrap();
    let c = Client::new(mock.endpoint()).with_protocol(Protocol::Json);
    smol::block_on(async {
        c.call("load.raw", vec!["".into(), Value::base64(bytes.clone())])
            .await
            .unwrap();
        let out = c
            .multicall(&[Call::new("load.raw", vec!["".into(), Value::base64(bytes)])])
            .await
            .unwrap();
        assert!(out[0].is_ok());
        assert_eq!(
            c.call("d.name", vec![m.torrents[0].hash.as_str().into()])
                .await
                .unwrap(),
            Value::from(m.torrents[0].name.as_str())
        );
    });
}
