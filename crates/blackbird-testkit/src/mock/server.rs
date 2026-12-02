use std::io;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

use rtorrent_rpc::{Endpoint, jsonrpc, scgi, xmlrpc};
use smol::channel::{Receiver, Sender};
use smol::future::FutureExt as _;
use smol::io::AsyncWriteExt;
use smol::net::TcpListener;
#[cfg(unix)]
use smol::net::unix::UnixListener;
use smol::{Executor, Timer};

use super::http::{TlsIdentity, serve_http};
use super::sim::Sim;

/// How the mock is populated and how badly it behaves.
#[derive(Debug, Clone)]
pub struct MockConfig {
    pub torrents: usize,
    pub seed: u64,
    /// Freeze the clock at this Unix time and stop rates changing (E38.1).
    pub frozen_at: Option<i64>,
    /// TCP bind address; port 0 picks a free one.
    pub tcp: Option<SocketAddr>,
    /// Also listen on a Unix socket (placed in the temp dir unless given).
    pub unix: Option<PathBuf>,
    pub latency: Duration,
    pub jitter: Duration,
    /// Fraction of requests answered with an injected fault (-500).
    pub fault_rate: f64,
    /// Fraction of connections closed without a response.
    pub drop_rate: f64,
    /// Fraction of requests that never get a response (until shutdown).
    pub hang_rate: f64,
    /// Fraction of responses replaced by malformed XML (SCGI, E11.2).
    pub garbage_rate: f64,
    /// Fraction of responses cut off halfway before the connection closes (SCGI, E11.2).
    pub truncate_rate: f64,
    /// Also serve HTTP(S) `POST /RPC2` on this address (port 0 picks a free one).
    pub http: Option<SocketAddr>,
    /// Require HTTP basic auth with these credentials.
    pub http_auth: Option<(String, String)>,
    /// Serve HTTPS with this certificate.
    pub http_tls: Option<TlsIdentity>,
    /// Send HTTP bodies with chunked transfer encoding.
    pub http_chunked: bool,
    /// Silently close HTTP connections after this many responses (an idle timeout).
    pub http_requests_per_connection: Option<usize>,
}

impl Default for MockConfig {
    fn default() -> Self {
        MockConfig {
            torrents: 100,
            seed: 0x5eed,
            frozen_at: None,
            tcp: Some(([127, 0, 0, 1], 0).into()),
            unix: None,
            latency: Duration::ZERO,
            jitter: Duration::ZERO,
            fault_rate: 0.0,
            drop_rate: 0.0,
            hang_rate: 0.0,
            garbage_rate: 0.0,
            truncate_rate: 0.0,
            http: None,
            http_auth: None,
            http_tls: None,
            http_chunked: false,
            http_requests_per_connection: None,
        }
    }
}

impl MockConfig {
    pub fn with_torrents(mut self, n: usize) -> Self {
        self.torrents = n;
        self
    }
}

pub(crate) struct Shared {
    pub(crate) sim: Mutex<Sim>,
    pub(crate) config: MockConfig,
    pub(crate) requests: AtomicUsize,
    pub(crate) connections: AtomicUsize,
}

/// A running mock daemon. Dropping it stops the server and removes its socket.
pub struct MockServer {
    shared: Arc<Shared>,
    tcp: Option<SocketAddr>,
    http: Option<SocketAddr>,
    unix: Option<PathBuf>,
    stop: Sender<()>,
    thread: Option<JoinHandle<()>>,
}

static SOCKET_SERIAL: AtomicUsize = AtomicUsize::new(0);

impl MockServer {
    pub fn start(config: MockConfig) -> io::Result<Self> {
        let sim = Sim::generate_with(config.torrents, config.seed, config.frozen_at);
        let shared = Arc::new(Shared {
            sim: Mutex::new(sim),
            config: config.clone(),
            requests: AtomicUsize::new(0),
            connections: AtomicUsize::new(0),
        });

        let tcp_listener = config
            .tcp
            .map(|addr| smol::block_on(TcpListener::bind(addr)))
            .transpose()?;
        let tcp = tcp_listener.as_ref().map(|l| l.local_addr()).transpose()?;
        let http_listener = config
            .http
            .map(|addr| smol::block_on(TcpListener::bind(addr)))
            .transpose()?;
        let http = http_listener.as_ref().map(|l| l.local_addr()).transpose()?;
        let tls = config.http_tls.as_ref().map(TlsIdentity::acceptor);

        #[cfg(unix)]
        let (unix_listener, unix) = {
            let path = config.unix.clone().unwrap_or_else(|| {
                let n = SOCKET_SERIAL.fetch_add(1, Ordering::Relaxed);
                std::env::temp_dir().join(format!("rstorrent-mock-{}-{n}.sock", std::process::id()))
            });
            let _ = std::fs::remove_file(&path);
            (Some(UnixListener::bind(&path)?), Some(path))
        };
        #[cfg(not(unix))]
        let unix = None;

        let (stop, stopped) = smol::channel::bounded::<()>(1);
        let thread_shared = shared.clone();
        let thread = std::thread::Builder::new()
            .name("rstorrent-mock".into())
            .spawn(move || {
                let ex = Arc::new(Executor::new());
                smol::block_on(ex.run(async {
                    if let Some(l) = tcp_listener {
                        let (sh, st) = (thread_shared.clone(), stopped.clone());
                        ex.spawn(accept_loop(ex.clone(), sh, st, Proto::Scgi, move || {
                                let l = l.clone();
                                async move {
                                    l.accept().await.map(|(s, _)| Box::new(s) as Box<dyn Conn>)
                                }
                            }))
                            .detach();
                    }
                    if let Some(l) = http_listener {
                        let (sh, st) = (thread_shared.clone(), stopped.clone());
                        ex.spawn(accept_loop(ex.clone(), sh, st, Proto::Http, move || {
                            let (l, tls) = (l.clone(), tls.clone());
                            async move {
                                let (s, _) = l.accept().await?;
                                Ok(match tls {
                                    Some(acceptor) => {
                                        Box::new(acceptor.accept(s).await?) as Box<dyn Conn>
                                    }
                                    None => Box::new(s) as Box<dyn Conn>,
                                })
                            }
                        }))
                        .detach();
                    }
                    #[cfg(unix)]
                    if let Some(l) = unix_listener {
                        let (sh, st) = (thread_shared.clone(), stopped.clone());
                        ex.spawn(accept_loop(ex.clone(), sh, st, Proto::Scgi, move || {
                                let l = l.clone();
                                async move {
                                    l.accept().await.map(|(s, _)| Box::new(s) as Box<dyn Conn>)
                                }
                            }))
                            .detach();
                    }
                    let _ = stopped.recv().await;
                    // Let every connection task see the shutdown and close its socket, so
                    // clients get EOF instead of a request that hangs until it times out.
                    Timer::after(Duration::from_millis(50)).await;
                }));
            })?;
        Ok(MockServer {
            shared,
            tcp,
            http,
            unix,
            stop,
            thread: Some(thread),
        })
    }

    pub fn tcp_endpoint(&self) -> Option<Endpoint> {
        self.tcp.map(|a| Endpoint::Tcp(a.to_string()))
    }

    pub fn unix_endpoint(&self) -> Option<Endpoint> {
        self.unix.clone().map(Endpoint::Unix)
    }

    /// `http(s)://127.0.0.1:<port>/RPC2` when HTTP is enabled.
    pub fn http_endpoint(&self) -> Option<Endpoint> {
        let scheme = if self.shared.config.http_tls.is_some() {
            "https"
        } else {
            "http"
        };
        self.http
            .map(|a| format!("{scheme}://{a}/RPC2").parse().expect("valid URL"))
    }

    /// Any endpoint, preferring TCP.
    pub fn endpoint(&self) -> Endpoint {
        self.tcp_endpoint()
            .or_else(|| self.unix_endpoint())
            .expect("mock listens somewhere")
    }

    /// Direct access to the simulation, for assertions and setting up scenarios.
    pub fn sim(&self) -> MutexGuard<'_, Sim> {
        self.shared.sim.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Connections accepted so far (all listeners).
    pub fn connection_count(&self) -> usize {
        self.shared.connections.load(Ordering::Relaxed)
    }

    /// Requests handled so far (each `system.multicall`/batch counts once).
    pub fn request_count(&self) -> usize {
        self.shared.requests.load(Ordering::Relaxed)
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        let _ = self.stop.close();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        if let Some(p) = &self.unix {
            let _ = std::fs::remove_file(p);
        }
    }
}

pub(crate) trait Conn: smol::io::AsyncRead + smol::io::AsyncWrite + Unpin + Send {}
impl<T: smol::io::AsyncRead + smol::io::AsyncWrite + Unpin + Send> Conn for T {}

#[derive(Clone, Copy)]
enum Proto {
    Scgi,
    Http,
}

async fn accept_loop<F, Fut>(
    ex: Arc<Executor<'static>>,
    shared: Arc<Shared>,
    stopped: Receiver<()>,
    proto: Proto,
    accept: F,
) where
    F: Fn() -> Fut + Send + 'static,
    Fut: std::future::Future<Output = io::Result<Box<dyn Conn>>> + Send,
{
    loop {
        let next = async { Some(accept().await) }.or(async {
            let _ = stopped.recv().await;
            None
        });
        match next.await {
            Some(Ok(conn)) => {
                shared.connections.fetch_add(1, Ordering::Relaxed);
                let (sh, st) = (shared.clone(), stopped.clone());
                ex.spawn(async move {
                    let serve = async {
                        Some(match proto {
                            Proto::Scgi => serve(conn, sh).await,
                            Proto::Http => serve_http(conn, sh).await,
                        })
                    }
                    .or(async {
                        let _ = st.recv().await;
                        None
                    });
                    let _ = serve.await;
                })
                .detach();
            }
            Some(Err(_)) => {
                Timer::after(Duration::from_millis(10)).await;
            }
            None => return,
        }
    }
}

async fn serve(mut conn: Box<dyn Conn>, shared: Arc<Shared>) -> io::Result<()> {
    let mut buf = Vec::with_capacity(4096);
    let req = loop {
        if super::http::read_more(&mut conn, &mut buf).await? == 0 {
            return Ok(());
        }
        match scgi::parse_request(&buf) {
            Ok(Some(req)) => break req,
            Ok(None) => continue,
            Err(_) => return Ok(()),
        }
    };
    shared.requests.fetch_add(1, Ordering::Relaxed);

    let Some(fault) = inject(&shared.config).await else {
        return Ok(());
    };

    let is_json = match req.header("CONTENT_TYPE") {
        Some(ct) if ct.starts_with(jsonrpc::CONTENT_TYPE) => true,
        Some(ct) if ct.starts_with(xmlrpc::CONTENT_TYPE) => false,
        // Like rtorrent: with no content type, sniff the body.
        _ => matches!(
            req.body.iter().find(|b| !b.is_ascii_whitespace()),
            Some(b'{' | b'[')
        ),
    };
    let (body, content_type) = if is_json {
        (
            handle_json(&shared, &req.body, fault),
            jsonrpc::CONTENT_TYPE,
        )
    } else {
        (
            handle_xml(&shared, &req.body, fault).into_bytes(),
            xmlrpc::CONTENT_TYPE,
        )
    };
    let (garbage, truncate) = {
        let mut rng = fastrand::Rng::new();
        (
            rng.f64() < shared.config.garbage_rate,
            rng.f64() < shared.config.truncate_rate,
        )
    };
    if garbage {
        let junk = b"<?xml version=\"1.0\"?><methodResponse><params><param><value><struct><member>";
        conn.write_all(&scgi::encode_response(junk, xmlrpc::CONTENT_TYPE))
            .await?;
        return Ok(());
    }
    if truncate {
        let full = scgi::encode_response(&body, content_type);
        conn.write_all(&full[..full.len() / 2]).await?;
        return Ok(());
    }
    if !body.is_empty() || !is_json {
        conn.write_all(&scgi::encode_response(&body, content_type))
            .await?;
    }
    conn.flush().await?;
    Ok(())
}

/// Apply the configured misbehaviour to one request. `None` means drop the connection;
/// `Some(true)` means answer with an injected fault. Hangs never return.
pub(crate) async fn inject(cfg: &MockConfig) -> Option<bool> {
    let (drop, hang, fault, jitter) = {
        let mut rng = fastrand::Rng::new();
        (
            rng.f64() < cfg.drop_rate,
            rng.f64() < cfg.hang_rate,
            rng.f64() < cfg.fault_rate,
            cfg.jitter.mul_f64(rng.f64()),
        )
    };
    if drop {
        return None;
    }
    if hang {
        std::future::pending::<()>().await;
    }
    if !cfg.latency.is_zero() || !jitter.is_zero() {
        Timer::after(cfg.latency + jitter).await;
    }
    Some(fault)
}

pub(crate) fn handle_xml(shared: &Shared, body: &[u8], inject_fault: bool) -> String {
    if inject_fault {
        let (code, msg) = super::Fault::injected().xml();
        return xmlrpc::encode_fault(code, &msg);
    }
    let (method, params) = match xmlrpc::decode_call(body) {
        Ok(c) => c,
        Err(e) => return xmlrpc::encode_fault(-503, &e.to_string()),
    };
    let result = shared
        .sim
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .call(&method, &params);
    match result {
        Ok(v) => xmlrpc::encode_response(&v)
            .unwrap_or_else(|e| xmlrpc::encode_fault(-500, &e.to_string())),
        Err(f) => {
            let (code, msg) = f.xml();
            xmlrpc::encode_fault(code, &msg)
        }
    }
}

pub(crate) fn handle_json(shared: &Shared, body: &[u8], inject_fault: bool) -> Vec<u8> {
    use serde_json::Value as Json;
    let (reqs, is_batch) = match jsonrpc::decode_requests(body) {
        Ok(r) => r,
        Err(err) => return serde_json::to_vec(&err).unwrap(),
    };
    let mut sim = shared.sim.lock().unwrap_or_else(|e| e.into_inner());
    let mut out = Vec::new();
    for r in reqs {
        let result = if inject_fault {
            Err(super::Fault::injected())
        } else {
            sim.call(&r.method, &r.params)
        };
        // Requests without an id are notifications: run them, answer nothing.
        let Some(id) = r.id else { continue };
        out.push(match result {
            Ok(v) => jsonrpc::result_object(id, &v),
            Err(f) => {
                let (code, msg) = f.json();
                jsonrpc::error_object(id, code, &msg)
            }
        });
    }
    match (is_batch, out.len()) {
        (_, 0) => Vec::new(),
        (false, _) => serde_json::to_vec(&out.pop().unwrap()).unwrap(),
        (true, _) => serde_json::to_vec(&Json::Array(out)).unwrap(),
    }
}
