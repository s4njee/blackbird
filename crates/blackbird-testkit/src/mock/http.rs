//! HTTP(S) front end for the mock (like nginx/ruTorrent's `/RPC2`), for testing the client's
//! HTTP transport: keep-alive, basic auth, chunked bodies, TLS, and servers that silently
//! drop kept-alive connections.

use std::sync::Arc;

use base64::Engine as _;
use rtorrent_rpc::{jsonrpc, xmlrpc};
use smol::io::{AsyncReadExt, AsyncWriteExt};

use super::server::{Conn, Shared, handle_json, handle_xml, inject};

/// A certificate and its PKCS#8 private key, DER encoded.
#[derive(Clone)]
pub struct TlsIdentity {
    pub cert_der: Vec<u8>,
    pub key_der: Vec<u8>,
}

impl std::fmt::Debug for TlsIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TlsIdentity { .. }")
    }
}

impl TlsIdentity {
    /// A fresh self-signed certificate for the given names (e.g. `localhost`, `127.0.0.1`).
    pub fn self_signed(names: &[&str]) -> Self {
        let ck = rcgen::generate_simple_self_signed(
            names.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
        )
        .expect("generate self-signed certificate");
        TlsIdentity {
            cert_der: ck.cert.der().to_vec(),
            key_der: ck.signing_key.serialize_der(),
        }
    }

    pub(crate) fn acceptor(&self) -> futures_rustls::TlsAcceptor {
        use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
        #[allow(deprecated)] // ring avoids cmake/nasm; post-quantum kx needs aws-lc-rs
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let config = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("protocol versions")
            .with_no_client_auth()
            .with_single_cert(
                vec![CertificateDer::from(self.cert_der.clone())],
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(self.key_der.clone())),
            )
            .expect("certificate and key match");
        futures_rustls::TlsAcceptor::from(Arc::new(config))
    }
}

pub(crate) async fn serve_http(
    mut conn: Box<dyn Conn>,
    shared: Arc<Shared>,
) -> std::io::Result<()> {
    let cfg = shared.config.clone();
    let expected_auth = cfg.http_auth.as_ref().map(|(u, p)| {
        format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD.encode(format!("{u}:{p}"))
        )
    });
    let mut buf = Vec::new();
    let mut served = 0usize;
    loop {
        // Request head.
        let head_end = loop {
            if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break i + 4;
            }
            if read_more(&mut conn, &mut buf).await? == 0 {
                return Ok(());
            }
        };
        let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
        let header = |name: &str| {
            head.lines().skip(1).find_map(|l| {
                let (k, v) = l.split_once(':')?;
                k.trim()
                    .eq_ignore_ascii_case(name)
                    .then(|| v.trim().to_owned())
            })
        };
        let len: usize = header("content-length")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        while buf.len() < head_end + len {
            if read_more(&mut conn, &mut buf).await? == 0 {
                return Ok(());
            }
        }
        let body: Vec<u8> = buf[head_end..head_end + len].to_vec();
        buf.drain(..head_end + len);
        let client_close = header("connection").is_some_and(|v| v.eq_ignore_ascii_case("close"));
        shared
            .requests
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);

        let Some(fault) = inject(&cfg).await else {
            return Ok(());
        };

        if expected_auth.is_some() && header("authorization") != expected_auth {
            conn.write_all(b"HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"rtorrent\"\r\nContent-Length: 0\r\n\r\n").await?;
            conn.flush().await?;
            continue;
        }
        let is_json =
            header("content-type").is_some_and(|ct| ct.starts_with(jsonrpc::CONTENT_TYPE));
        let (payload, ct) = if is_json {
            (handle_json(&shared, &body, fault), jsonrpc::CONTENT_TYPE)
        } else {
            (
                handle_xml(&shared, &body, fault).into_bytes(),
                xmlrpc::CONTENT_TYPE,
            )
        };
        let mut resp = format!("HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\n").into_bytes();
        if cfg.http_chunked {
            resp.extend_from_slice(b"Transfer-Encoding: chunked\r\n\r\n");
            for piece in payload.chunks(1000) {
                resp.extend_from_slice(format!("{:x}\r\n", piece.len()).as_bytes());
                resp.extend_from_slice(piece);
                resp.extend_from_slice(b"\r\n");
            }
            resp.extend_from_slice(b"0\r\n\r\n");
        } else {
            resp.extend_from_slice(format!("Content-Length: {}\r\n\r\n", payload.len()).as_bytes());
            resp.extend_from_slice(&payload);
        }
        conn.write_all(&resp).await?;
        conn.flush().await?;
        served += 1;
        // Simulate an idle timeout: close without telling the client.
        if client_close
            || cfg
                .http_requests_per_connection
                .is_some_and(|n| served >= n)
        {
            return Ok(());
        }
    }
}

/// Append available bytes to `buf` (heap-allocated, so futures stay small).
pub(crate) async fn read_more(
    conn: &mut Box<dyn Conn>,
    buf: &mut Vec<u8>,
) -> std::io::Result<usize> {
    let len = buf.len();
    buf.resize(len + 64 * 1024, 0);
    let n = conn.read(&mut buf[len..]).await;
    buf.truncate(len + *n.as_ref().unwrap_or(&0));
    n
}
