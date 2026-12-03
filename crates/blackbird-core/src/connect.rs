//! Connecting to a profile: protocol negotiation, a "Test connection" report with clear
//! errors, and finding local rtorrent sockets on first run (plan E1.6).

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rtorrent_rpc::cmd::{system, view};
use rtorrent_rpc::{Client, Endpoint, Error, Protocol};

use crate::profile::{Profile, ProfileError, ProtocolPreference};

/// What "Test connection" shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionReport {
    pub client_version: String,
    pub library_version: String,
    pub protocol: Protocol,
    /// Round trip of one `system.client_version` call.
    pub latency: Duration,
    pub torrents: u64,
    /// Set when the daemon isn't a version Blackbird targets (it still connects).
    pub warning: Option<String>,
}

/// A connection failure, phrased for the user.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConnectError {
    #[error("{0}")]
    BadProfile(String),
    #[error("socket not found: {0} (is rtorrent running with network.scgi.open_local?)")]
    SocketNotFound(PathBuf),
    #[error("permission denied: {0} (check the socket's owner and mode)")]
    PermissionDenied(String),
    #[error("connection refused by {0} (is rtorrent listening there?)")]
    Refused(String),
    #[error("wrong user name or password (HTTP 401)")]
    Unauthorized,
    #[error("{endpoint} answered, but not like rtorrent: {detail}")]
    NotRtorrent { endpoint: String, detail: String },
    #[error("{endpoint} stopped mid-response ({detail}); is the daemon restarting or overloaded?")]
    Interrupted { endpoint: String, detail: String },
    #[error("no answer from {endpoint} within {timeout:?}")]
    Timeout { endpoint: String, timeout: Duration },
    #[error("TLS: {0}")]
    Tls(String),
    /// SCGI over SSH: auth, host key, reachability or the remote socket (E25.2).
    #[error("{0}")]
    Ssh(rtorrent_rpc::ssh::SshError),
    #[error("{0}")]
    Other(String),
}

impl From<ProfileError> for ConnectError {
    fn from(e: ProfileError) -> Self {
        ConnectError::BadProfile(e.to_string())
    }
}

/// Map a transport/protocol error to what went wrong from the user's point of view.
pub fn classify(endpoint: &Endpoint, e: Error) -> ConnectError {
    let ep = endpoint.to_string();
    match e {
        Error::Io(io) => match (io.kind(), endpoint) {
            (ErrorKind::NotFound, Endpoint::Unix(p)) => ConnectError::SocketNotFound(p.clone()),
            (ErrorKind::PermissionDenied, _) => ConnectError::PermissionDenied(ep),
            (ErrorKind::ConnectionRefused, Endpoint::Unix(p)) if !p.exists() => {
                ConnectError::SocketNotFound(p.clone())
            }
            (ErrorKind::ConnectionRefused, _) => ConnectError::Refused(ep),
            _ => ConnectError::Other(format!("{ep}: {io}")),
        },
        Error::Status(401) => ConnectError::Unauthorized,
        Error::Status(code) => ConnectError::NotRtorrent {
            endpoint: ep,
            detail: format!("HTTP status {code}"),
        },
        Error::Scgi(d) if d.starts_with(rtorrent_rpc::scgi::INTERRUPTED) => {
            ConnectError::Interrupted {
                endpoint: ep,
                detail: d
                    .trim_start_matches(rtorrent_rpc::scgi::INTERRUPTED)
                    .trim_start_matches(": ")
                    .to_owned(),
            }
        }
        Error::Scgi(d) | Error::Http(d) | Error::Decode(d) => ConnectError::NotRtorrent {
            endpoint: ep,
            detail: d,
        },
        Error::Fault { code, message } => ConnectError::NotRtorrent {
            endpoint: ep,
            detail: format!("fault {code}: {message}"),
        },
        Error::Timeout(timeout) => ConnectError::Timeout {
            endpoint: ep,
            timeout,
        },
        Error::Tls(m) => ConnectError::Tls(m),
        Error::Ssh(e) => ConnectError::Ssh(e),
        other => ConnectError::Other(other.to_string()),
    }
}

/// The rtorrent series Blackbird is built and tested against.
pub const SUPPORTED_SERIES: &str = "0.15.";

/// Connect: build the client, negotiate the protocol, and report on the daemon.
pub async fn connect(
    profile: &Profile,
    password: Option<&str>,
    timeout: Duration,
) -> Result<(Client, ConnectionReport), ConnectError> {
    let base = profile.client(password, Some(timeout))?;
    let endpoint = base.endpoint().clone();
    let err = |e| classify(&endpoint, e);
    let client = match profile.protocol {
        ProtocolPreference::Auto => {
            let p = base.detect_protocol().await.map_err(err)?;
            base.with_protocol(p)
        }
        _ => base,
    };
    let start = Instant::now();
    let version = client.run(&system::client_version()).await.map_err(err)?;
    let latency = start.elapsed();
    let client_version = version.as_str().unwrap_or_default().to_owned();
    if client_version.is_empty() {
        return Err(ConnectError::NotRtorrent {
            endpoint: endpoint.to_string(),
            detail: "system.client_version returned no version".into(),
        });
    }
    let library_version = client
        .run(&system::library_version())
        .await
        .map_err(err)?
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let torrents = client
        .run(&view::size("main"))
        .await
        .map_err(err)?
        .as_i64()
        .unwrap_or(0)
        .max(0) as u64;
    let warning = (!client_version.starts_with(SUPPORTED_SERIES)).then(|| {
        format!("rtorrent {client_version} is not a 0.15.x release; Blackbird is tested against 0.15 and some features may not work")
    });
    if let Some(w) = &warning {
        tracing::warn!("{w}");
    }
    tracing::info!(endpoint = %endpoint, version = %client_version, protocol = ?client.protocol(), torrents, "connected");
    Ok((
        client.clone(),
        ConnectionReport {
            client_version,
            library_version,
            protocol: client.protocol(),
            latency,
            torrents,
            warning,
        },
    ))
}

/// "Test connection" from the profile dialog.
pub async fn test_connection(
    profile: &Profile,
    password: Option<&str>,
) -> Result<ConnectionReport, ConnectError> {
    connect(profile, password, Duration::from_secs(10))
        .await
        .map(|(_, r)| r)
}

/// Unix sockets where rtorrent is commonly configured, existing ones first-found order.
/// `network.scgi.open_local` lines in the user's rtorrent.rc are checked too.
pub fn detect_sockets() -> Vec<PathBuf> {
    let home = dirs::home_dir();
    // Blackbird's own rtorrent first (ADR-0014).
    let mut candidates: Vec<PathBuf> = crate::managed::socket().into_iter().collect();
    for rc in [
        home.as_ref().map(|h| h.join(".rtorrent.rc")),
        dirs::config_dir().map(|c| c.join("rtorrent/rtorrent.rc")),
    ]
    .into_iter()
    .flatten()
    {
        if let Ok(text) = std::fs::read_to_string(&rc) {
            candidates.extend(scgi_sockets_in_rc(&text, home.as_deref()));
        }
    }
    if let Some(run) = dirs::runtime_dir() {
        candidates.push(run.join("rtorrent/rpc.socket"));
        candidates.push(run.join("rtorrent.sock"));
    }
    if let Some(data) = dirs::data_dir() {
        candidates.push(data.join("rtorrent/rpc.socket"));
    }
    if let Some(h) = &home {
        candidates.extend([
            h.join("rtorrent/.rtorrent.sock"),
            h.join(".rtorrent.sock"),
            h.join(".session/rpc.socket"),
            h.join("rtorrent/session/rpc.socket"),
        ]);
    }
    candidates
        .extend(["/run/rtorrent/rpc.socket", "/var/run/rtorrent/rpc.socket"].map(PathBuf::from));
    let mut found = Vec::new();
    for c in candidates {
        if is_socket(&c) && !found.contains(&c) {
            found.push(c);
        }
    }
    found
}

/// `network.scgi.open_local = /path` (also `scgi_local`, the pre-0.9 name), with `~` expanded.
fn scgi_sockets_in_rc(text: &str, home: Option<&Path>) -> Vec<PathBuf> {
    text.lines()
        .filter_map(|l| {
            let l = l.trim();
            let (k, v) = l.split_once('=')?;
            let k = k.trim();
            if k != "network.scgi.open_local" && k != "scgi_local" {
                return None;
            }
            let v = v.trim().trim_matches('"');
            match (v.strip_prefix("~/"), home) {
                (Some(rest), Some(h)) => Some(h.join(rest)),
                _ if v.starts_with('/') => Some(PathBuf::from(v)),
                _ => None,
            }
        })
        .collect()
}

#[cfg(unix)]
fn is_socket(p: &Path) -> bool {
    use std::os::unix::fs::FileTypeExt;
    std::fs::metadata(p)
        .map(|m| m.file_type().is_socket())
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_socket(_: &Path) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rc_parsing() {
        let rc = "# comment\nnetwork.scgi.open_local = ~/rt/rpc.socket\nscgi_local=/tmp/old.sock\nnetwork.port_range.set = 1-2\nnetwork.scgi.open_local = relative.sock\n";
        assert_eq!(
            scgi_sockets_in_rc(rc, Some(Path::new("/home/u"))),
            vec![
                PathBuf::from("/home/u/rt/rpc.socket"),
                PathBuf::from("/tmp/old.sock")
            ]
        );
    }

    #[test]
    fn classification() {
        let unix = Endpoint::Unix("/nope/rpc.socket".into());
        let io = |k| Error::Io(std::io::Error::from(k));
        assert_eq!(
            classify(&unix, io(ErrorKind::NotFound)),
            ConnectError::SocketNotFound("/nope/rpc.socket".into())
        );
        assert!(matches!(
            classify(&unix, io(ErrorKind::PermissionDenied)),
            ConnectError::PermissionDenied(_)
        ));
        let tcp = Endpoint::Tcp("h:1".into());
        assert!(matches!(
            classify(&tcp, io(ErrorKind::ConnectionRefused)),
            ConnectError::Refused(_)
        ));
        assert_eq!(
            classify(&tcp, Error::Status(401)),
            ConnectError::Unauthorized
        );
        assert!(matches!(
            classify(&tcp, Error::Decode("x".into())),
            ConnectError::NotRtorrent { .. }
        ));
        assert!(
            classify(&tcp, Error::Status(401))
                .to_string()
                .contains("password")
        );
    }
}
