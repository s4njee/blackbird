//! `transport::http_get` for client-side `.torrent` downloads (plan E6.2).

use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::Duration;

use rtorrent_rpc::Error;
use rtorrent_rpc::transport::http_get;

/// Serve one canned response per path; returns the base URL.
fn serve(routes: Vec<(&'static str, String)>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let path = req.split_whitespace().nth(1).unwrap_or("/").to_owned();
            let resp = routes
                .iter()
                .find(|(p, _)| *p == path)
                .map(|(_, r)| r.clone())
                .unwrap_or_else(|| "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".into());
            let _ = s.write_all(resp.as_bytes());
        }
    });
    format!("http://{addr}")
}

#[test]
fn follows_redirects_and_decodes_bodies() {
    let base = serve(vec![
        ("/start", "HTTP/1.1 302 Found\r\nLocation: /files/a.torrent\r\nContent-Length: 0\r\n\r\n".into()),
        ("/files/a.torrent", "HTTP/1.1 301 Moved\r\nLocation: b.torrent\r\n\r\n".into()),
        ("/files/b.torrent", "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nd1:a\r\n3\r\ni1e\r\n1\r\ne\r\n0\r\n\r\n".into()),
        ("/big", format!("HTTP/1.1 200 OK\r\nContent-Length: 5000\r\n\r\n{}", "x".repeat(5000))),
    ]);
    let body = smol::block_on(http_get(
        &format!("{base}/start"),
        1 << 20,
        Duration::from_secs(5),
    ))
    .unwrap();
    assert_eq!(body, b"d1:ai1ee");
    let big = smol::block_on(http_get(
        &format!("{base}/big"),
        1000,
        Duration::from_secs(5),
    ));
    assert!(matches!(big, Err(Error::Http(_))), "{big:?}");
    let missing = smol::block_on(http_get(
        &format!("{base}/nope"),
        1000,
        Duration::from_secs(5),
    ));
    assert!(matches!(missing, Err(Error::Status(404))), "{missing:?}");
    assert!(smol::block_on(http_get("ftp://x/y", 10, Duration::from_secs(1))).is_err());
}
