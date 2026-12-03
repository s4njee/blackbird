use std::fmt;
use std::path::PathBuf;

use crate::Error;

/// Where rtorrent's RPC interface is reachable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Endpoint {
    /// `network.scgi.open_local`: a Unix domain socket.
    Unix(PathBuf),
    /// `network.scgi.open_port`: `host:port`.
    Tcp(String),
    /// An HTTP(S) front end (nginx/ruTorrent style `/RPC2`) that forwards to SCGI.
    Http(HttpUrl),
    /// rtorrent's Unix socket on another machine, reached through an `ssh -L` tunnel
    /// (`ssh://[user@]host[:port]/path/to/rpc.socket`, ADR-0011).
    Ssh(crate::ssh::SshUrl),
}

/// A parsed `http://` or `https://` URL. Credentials are never part of it; pass them to
/// [`crate::ClientBuilder::basic_auth`] so they stay out of logs and config files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpUrl {
    pub tls: bool,
    pub host: String,
    pub port: u16,
    pub path: String,
}

impl HttpUrl {
    /// `host` or `host:port` as sent in the `Host` header (default ports omitted).
    pub fn authority(&self) -> String {
        let default = if self.tls { 443 } else { 80 };
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        if self.port == default {
            host
        } else {
            format!("{host}:{}", self.port)
        }
    }

    /// `host:port` for connecting.
    pub fn socket_addr(&self) -> String {
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        format!("{host}:{}", self.port)
    }
}

impl std::str::FromStr for Endpoint {
    type Err = Error;

    /// Accepts `unix:///path`, a bare absolute path, `scgi://host:port`, or
    /// `http(s)://host[:port][/path]` (path defaults to `/RPC2`).
    fn from_str(s: &str) -> Result<Self, Error> {
        let bad = |why| Error::Endpoint(s.to_owned(), why);
        if let Some(path) = s.strip_prefix("unix://") {
            if path.is_empty() {
                return Err(bad("missing socket path"));
            }
            return Ok(Endpoint::Unix(path.into()));
        }
        if s.starts_with('/') {
            return Ok(Endpoint::Unix(s.into()));
        }
        if let Some(rest) = s.strip_prefix("ssh://") {
            let (authority, socket) = match rest.find('/') {
                Some(i) => (&rest[..i], &rest[i..]),
                None => return Err(bad("expected ssh://user@host/path/to/rpc.socket")),
            };
            if socket.len() < 2 {
                return Err(bad("missing the remote socket path"));
            }
            let (user, hostport) = match authority.rsplit_once('@') {
                Some((u, h)) if !u.is_empty() => (Some(u.to_owned()), h),
                Some(_) => return Err(bad("empty user name")),
                None => (None, authority),
            };
            let (host, port) = split_host_port(hostport).ok_or_else(|| bad("bad host or port"))?;
            if host.is_empty() {
                return Err(bad("missing host"));
            }
            return Ok(Endpoint::Ssh(crate::ssh::SshUrl {
                user,
                host: host.to_owned(),
                port,
                socket: socket.to_owned(),
            }));
        }
        if let Some(addr) = s.strip_prefix("scgi://") {
            let addr = addr.trim_end_matches('/');
            return match split_host_port(addr) {
                Some((_, Some(_))) => Ok(Endpoint::Tcp(addr.to_owned())),
                _ => Err(bad("expected scgi://host:port")),
            };
        }
        let (tls, rest) = if let Some(r) = s.strip_prefix("https://") {
            (true, r)
        } else if let Some(r) = s.strip_prefix("http://") {
            (false, r)
        } else {
            return Err(bad(
                "expected unix:///path, scgi://host:port, ssh://user@host/path or http(s)://host/RPC2",
            ));
        };
        let (authority, path) = match rest.find('/') {
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, "/RPC2"),
        };
        if authority.contains('@') {
            return Err(bad("put credentials in the profile, not the URL"));
        }
        let (host, port) = split_host_port(authority).ok_or_else(|| bad("bad host or port"))?;
        if host.is_empty() {
            return Err(bad("missing host"));
        }
        Ok(Endpoint::Http(HttpUrl {
            tls,
            host: host.to_owned(),
            port: port.unwrap_or(if tls { 443 } else { 80 }),
            path: if path.is_empty() {
                "/RPC2".into()
            } else {
                path.to_owned()
            },
        }))
    }
}

/// Split `host`, `host:port`, `[v6]` or `[v6]:port`.
fn split_host_port(s: &str) -> Option<(&str, Option<u16>)> {
    if let Some(rest) = s.strip_prefix('[') {
        let end = rest.find(']')?;
        let host = &rest[..end];
        return match &rest[end + 1..] {
            "" => Some((host, None)),
            p => Some((host, Some(p.strip_prefix(':')?.parse().ok()?))),
        };
    }
    match s.rsplit_once(':') {
        Some((h, p)) => Some((h, Some(p.parse().ok()?))),
        None => Some((s, None)),
    }
}

impl fmt::Display for Endpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Endpoint::Unix(p) => write!(f, "unix://{}", p.display()),
            Endpoint::Tcp(a) => write!(f, "scgi://{a}"),
            Endpoint::Http(u) => write!(
                f,
                "{}://{}{}",
                if u.tls { "https" } else { "http" },
                u.authority(),
                u.path
            ),
            Endpoint::Ssh(u) => write!(f, "{u}"),
        }
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn ssh_urls() {
        let e: Endpoint = "ssh://me@seedbox:2222/home/me/.rtorrent/rpc.socket"
            .parse()
            .unwrap();
        let Endpoint::Ssh(u) = &e else {
            panic!("{e:?}")
        };
        assert_eq!(
            (
                u.user.as_deref(),
                u.host.as_str(),
                u.port,
                u.socket.as_str()
            ),
            (
                Some("me"),
                "seedbox",
                Some(2222),
                "/home/me/.rtorrent/rpc.socket"
            )
        );
        assert_eq!(
            e.to_string(),
            "ssh://me@seedbox:2222/home/me/.rtorrent/rpc.socket"
        );
        let bare: Endpoint = "ssh://box/run/rpc.socket".parse().unwrap();
        assert!(matches!(bare, Endpoint::Ssh(u) if u.user.is_none() && u.port.is_none()));
        assert!("ssh://box".parse::<Endpoint>().is_err());
        assert!("ssh://@box/x".parse::<Endpoint>().is_err());
    }

    use super::*;

    #[test]
    fn parsing() {
        assert_eq!(
            "unix:///run/rt.sock".parse::<Endpoint>().unwrap(),
            Endpoint::Unix("/run/rt.sock".into())
        );
        assert_eq!(
            "/run/rt.sock".parse::<Endpoint>().unwrap(),
            Endpoint::Unix("/run/rt.sock".into())
        );
        assert_eq!(
            "scgi://127.0.0.1:5000".parse::<Endpoint>().unwrap(),
            Endpoint::Tcp("127.0.0.1:5000".into())
        );
        assert_eq!(
            "scgi://[::1]:5000".parse::<Endpoint>().unwrap(),
            Endpoint::Tcp("[::1]:5000".into())
        );
        let Endpoint::Http(u) = "https://seedbox.example/rutorrent/RPC2".parse().unwrap() else {
            panic!()
        };
        assert_eq!(
            (u.tls, u.host.as_str(), u.port, u.path.as_str()),
            (true, "seedbox.example", 443, "/rutorrent/RPC2")
        );
        let Endpoint::Http(u) = "http://127.0.0.1:18080".parse().unwrap() else {
            panic!()
        };
        assert_eq!(
            (u.port, u.path.as_str(), u.authority()),
            (18080, "/RPC2", "127.0.0.1:18080".to_owned())
        );
        assert_eq!(
            "https://[::1]:8443/RPC2"
                .parse::<Endpoint>()
                .unwrap()
                .to_string(),
            "https://[::1]:8443/RPC2"
        );
        for bad in [
            "scgi://host",
            "unix://",
            "localhost:5000",
            "https://user:pw@x/RPC2",
            "http://:80/",
            "http://x:notaport/",
        ] {
            assert!(bad.parse::<Endpoint>().is_err(), "{bad} should fail");
        }
    }
}
