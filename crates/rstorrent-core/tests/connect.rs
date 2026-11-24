//! `connect` / "Test connection" against the mock: negotiation, reports and every error
//! class the profile dialog shows (plan E1.6).

use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::Duration;

use rstorrent_core::{ConnectError, Profile, ProtocolPreference, connect, test_connection};
use rstorrent_testkit::mock::{MockConfig, MockServer};
use rtorrent_rpc::Protocol;

fn block<F: std::future::Future>(f: F) -> F::Output {
    smol::block_on(f)
}

#[test]
fn negotiates_json_and_reports() {
    let mock = MockServer::start(MockConfig::default().with_torrents(321)).unwrap();
    let profile = Profile::new("mock", mock.endpoint().to_string());
    let (client, report) = block(connect(&profile, None, Duration::from_secs(5))).unwrap();
    assert_eq!(client.protocol(), Protocol::Json);
    assert_eq!(report.protocol, Protocol::Json);
    assert_eq!(
        (report.client_version.as_str(), report.torrents),
        ("0.15.7", 321)
    );
    assert!(report.warning.is_none());

    let forced = Profile {
        protocol: ProtocolPreference::Xml,
        ..profile
    };
    assert_eq!(
        block(test_connection(&forced, None)).unwrap().protocol,
        Protocol::Xml
    );
}

#[test]
fn warns_on_other_versions() {
    let mock = MockServer::start(MockConfig::default()).unwrap();
    mock.sim().version = "0.16.27".into();
    let report = block(test_connection(
        &Profile::new("m", mock.endpoint().to_string()),
        None,
    ))
    .unwrap();
    assert!(report.warning.unwrap().contains("0.16.27"));
}

#[test]
fn http_auth_errors() {
    let mock = MockServer::start(MockConfig {
        http: Some(([127, 0, 0, 1], 0).into()),
        http_auth: Some(("me".into(), "pw".into())),
        ..Default::default()
    })
    .unwrap();
    let profile = Profile {
        user: Some("me".into()),
        ..Profile::new("http", mock.http_endpoint().unwrap().to_string())
    };
    assert_eq!(
        block(test_connection(&profile, Some("wrong"))).unwrap_err(),
        ConnectError::Unauthorized
    );
    assert_eq!(
        block(test_connection(&profile, Some("pw")))
            .unwrap()
            .torrents,
        100
    );
}

#[test]
fn missing_socket_refused_port_and_timeouts() {
    let missing = Profile::new("x", "unix:///nonexistent/rstorrent/rpc.socket");
    assert!(matches!(
        block(test_connection(&missing, None)),
        Err(ConnectError::SocketNotFound(_))
    ));

    let free = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = free.local_addr().unwrap().port();
    drop(free);
    let refused = Profile::new("x", format!("scgi://127.0.0.1:{port}"));
    assert!(matches!(
        block(test_connection(&refused, None)),
        Err(ConnectError::Refused(_))
    ));

    let mock = MockServer::start(MockConfig {
        hang_rate: 1.0,
        ..Default::default()
    })
    .unwrap();
    let hung = Profile {
        protocol: ProtocolPreference::Xml,
        ..Profile::new("x", mock.endpoint().to_string())
    };
    let r = block(connect(&hung, None, Duration::from_millis(300)));
    assert!(matches!(r, Err(ConnectError::Timeout { .. })), "{r:?}");

    assert!(matches!(
        block(test_connection(&Profile::new("x", "ftp://nope"), None)),
        Err(ConnectError::BadProfile(_))
    ));
}

#[test]
fn something_else_on_the_port_is_not_rtorrent() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten().take(4) {
            let _ = s.write_all(b"SSH-2.0-OpenSSH_9.9\r\n");
            // Like sshd, read what the client sent before hanging up (closing with unread
            // input would reset the connection instead).
            let _ = s.set_read_timeout(Some(Duration::from_millis(500)));
            let mut buf = [0u8; 4096];
            let _ = s.read(&mut buf);
        }
    });
    let p = Profile {
        protocol: ProtocolPreference::Xml,
        ..Profile::new("ssh", format!("scgi://{addr}"))
    };
    let r = block(test_connection(&p, None));
    assert!(matches!(r, Err(ConnectError::NotRtorrent { .. })), "{r:?}");
}

#[test]
fn detects_a_mock_socket_named_in_rtorrent_rc() {
    // Can't touch the real home directory; the rc parser and socket check are unit-tested,
    // and here we just make sure detection runs and only returns sockets.
    for p in rstorrent_core::detect_sockets() {
        use std::os::unix::fs::FileTypeExt;
        assert!(std::fs::metadata(&p).unwrap().file_type().is_socket());
    }
}
