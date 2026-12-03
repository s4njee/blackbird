//! SCGI over SSH (plan E25.2, ADR-0011): a managed `ssh -N -L` child forwards a private
//! local Unix socket to rtorrent's socket on the remote machine, and requests go over the
//! local socket as plain SCGI.
//!
//! ssh runs with `BatchMode=yes`, so it uses the user's agent, keys and `~/.ssh/config` but
//! never prompts: an unknown or changed host key, a refused key or an unreachable host make
//! it exit, and its message is turned into an [`SshError`]. The tunnel lives as long as the
//! client; when ssh dies, requests fail and the caller's reconnect logic (with its backoff)
//! builds a new client and so a new tunnel.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::Error;

/// `ssh://[user@]host[:port]/path/to/rpc.socket`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshUrl {
    pub user: Option<String>,
    pub host: String,
    pub port: Option<u16>,
    /// rtorrent's socket on the remote machine.
    pub socket: String,
}

impl SshUrl {
    /// `user@host` or `host`, as ssh takes it.
    pub fn destination(&self) -> String {
        match &self.user {
            Some(u) => format!("{u}@{}", self.host),
            None => self.host.clone(),
        }
    }
}

impl std::fmt::Display for SshUrl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        write!(f, "ssh://")?;
        if let Some(u) = &self.user {
            write!(f, "{u}@")?;
        }
        write!(f, "{host}")?;
        if let Some(p) = self.port {
            write!(f, ":{p}")?;
        }
        write!(f, "{}", self.socket)
    }
}

/// Why an SSH tunnel couldn't carry a request.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SshError {
    #[error("ssh isn't installed (or BLACKBIRD_SSH doesn't name a program)")]
    NotInstalled,
    #[error(
        "{host} isn't in your known hosts. Connect once with `ssh {host}` in a terminal to check and accept its key"
    )]
    HostKeyUnknown { host: String },
    #[error(
        "{host}'s host key has changed. If that's expected, remove the old key with `ssh-keygen -R {host}` and connect once with ssh"
    )]
    HostKeyChanged { host: String },
    #[error("{host} refused the login: {detail}. Add your key to ssh-agent or ~/.ssh/config")]
    AuthFailed { host: String, detail: String },
    #[error("can't reach {host}: {detail}")]
    Unreachable { host: String, detail: String },
    /// sshd couldn't open the socket. OpenSSH doesn't say why ("open failed"), so this
    /// covers a wrong path, rtorrent not running, and forwarding turned off.
    #[error(
        "{host} couldn't open {socket}: check that rtorrent is running there with that socket (network.scgi.open_local), and that its sshd allows AllowStreamLocalForwarding"
    )]
    RemoteSocketMissing { host: String, socket: String },
    #[error("ssh to {host} failed: {detail}")]
    Other { host: String, detail: String },
}

/// What ssh printed, read into a buffer as it arrives.
type Stderr = Arc<Mutex<String>>;

/// A running `ssh -N -L` forward. Killed, and its socket removed, when dropped.
pub(crate) struct Tunnel {
    url: SshUrl,
    child: Child,
    local: PathBuf,
    stderr: Stderr,
}

impl Tunnel {
    /// Start ssh and wait until the local socket exists, or ssh exits with an error.
    /// `identity` is a public key (as `ssh-add -L` prints it) to use from the agent.
    pub async fn open(
        url: &SshUrl,
        identity: Option<&str>,
        wait: Duration,
    ) -> Result<Tunnel, Error> {
        let local = local_socket(url)?;
        let _ = std::fs::remove_file(&local);
        let program = std::env::var_os("BLACKBIRD_SSH").unwrap_or_else(|| "ssh".into());
        let mut cmd = Command::new(program);
        cmd.args([
            "-N",
            "-o",
            "BatchMode=yes",
            "-o",
            "ExitOnForwardFailure=yes",
            "-o",
            "StreamLocalBindUnlink=yes",
            // The forwarded socket is created 0600.
            "-o",
            "StreamLocalBindMask=0177",
            "-o",
            "ServerAliveInterval=15",
            "-o",
            "ServerAliveCountMax=3",
            "-L",
        ])
        .arg(format!("{}:{}", local.display(), url.socket));
        if let Some(p) = url.port {
            cmd.arg("-p").arg(p.to_string());
        }
        if let Some(key) = identity {
            // ssh takes a public key with -i and signs with the agent's matching key.
            let file = local.with_extension("pub");
            write_private(&file, &format!("{}\n", key.trim()))?;
            cmd.arg("-i").arg(&file).args(["-o", "IdentitiesOnly=yes"]);
        }
        cmd.arg(url.destination())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        let mut child = cmd.spawn().map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => Error::Ssh(SshError::NotInstalled),
            _ => Error::Io(e),
        })?;
        let stderr: Stderr = Arc::default();
        if let Some(mut pipe) = child.stderr.take() {
            let buf = stderr.clone();
            std::thread::spawn(move || {
                let mut chunk = [0u8; 1024];
                while let Ok(n) = pipe.read(&mut chunk) {
                    if n == 0 {
                        break;
                    }
                    let mut b = buf.lock().unwrap();
                    b.push_str(&String::from_utf8_lossy(&chunk[..n]));
                    // Keep the tail only: ssh repeats channel errors per request.
                    if b.len() > 16 * 1024 {
                        let cut = b.len() - 8 * 1024;
                        b.drain(..cut);
                    }
                }
            });
        }
        let mut tunnel = Tunnel {
            url: url.clone(),
            child,
            local,
            stderr,
        };
        let deadline = Instant::now() + wait;
        loop {
            if let Some(status) = tunnel.child.try_wait()? {
                // Give the reader a moment to collect the last line.
                async_io::Timer::after(Duration::from_millis(50)).await;
                return Err(Error::Ssh(tunnel.diagnose().unwrap_or_else(|| {
                    SshError::Other {
                        host: url.host.clone(),
                        detail: format!("ssh exited with {status}"),
                    }
                })));
            }
            if tunnel.local.exists() {
                tracing::info!(target = %url, socket = %tunnel.local.display(), "ssh tunnel up");
                return Ok(tunnel);
            }
            if Instant::now() >= deadline {
                return Err(Error::Ssh(SshError::Unreachable {
                    host: url.host.clone(),
                    detail: format!("ssh didn't connect within {wait:?}"),
                }));
            }
            async_io::Timer::after(Duration::from_millis(50)).await;
        }
    }

    pub fn local(&self) -> &Path {
        &self.local
    }

    /// Still running?
    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// The error ssh reported, if its output names one.
    pub fn diagnose(&self) -> Option<SshError> {
        classify(&self.stderr.lock().unwrap(), &self.url)
    }
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(&self.local);
        let _ = std::fs::remove_file(self.local.with_extension("pub"));
    }
}

/// Write a file only this user can read.
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)?.write_all(text.as_bytes())
}

/// A key the SSH agent holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentKey {
    /// The public key line, as `ssh-add -L` prints it.
    pub line: String,
    /// Its comment (often the key file or `user@host`), else its type.
    pub label: String,
}

/// The agent's keys (`ssh-add -L`); empty when there's no agent or it holds none.
pub fn agent_keys() -> Vec<AgentKey> {
    let Ok(out) = Command::new("ssh-add").arg("-L").output() else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    parse_agent_keys(&String::from_utf8_lossy(&out.stdout))
}

fn parse_agent_keys(text: &str) -> Vec<AgentKey> {
    text.lines()
        .filter(|l| l.starts_with("ssh-") || l.starts_with("ecdsa-") || l.starts_with("sk-"))
        .map(|l| {
            let mut parts = l.splitn(3, ' ');
            let kind = parts.next().unwrap_or_default();
            let _blob = parts.next();
            let comment = parts.next().unwrap_or_default().trim();
            let kind = kind.trim_start_matches("ssh-").trim_start_matches("sk-");
            AgentKey {
                line: l.trim().to_owned(),
                label: if comment.is_empty() {
                    kind.to_owned()
                } else {
                    format!("{comment} ({kind})")
                },
            }
        })
        .collect()
}

/// Map ssh's messages to an error. `None` when it said nothing recognisable.
pub fn classify(stderr: &str, url: &SshUrl) -> Option<SshError> {
    let host = url.host.clone();
    let line = |needle: &str| {
        stderr
            .lines()
            .find(|l| l.contains(needle))
            .map(|l| l.trim().to_owned())
    };
    if stderr.contains("REMOTE HOST IDENTIFICATION HAS CHANGED") {
        return Some(SshError::HostKeyChanged { host });
    }
    if stderr.contains("Host key verification failed")
        || stderr.contains("No ED25519 host key is known")
        || stderr.contains("No RSA host key is known")
        || stderr.contains("No ECDSA host key is known")
    {
        return Some(SshError::HostKeyUnknown { host });
    }
    if let Some(l) = line("Permission denied") {
        return Some(SshError::AuthFailed {
            host,
            detail: l.trim_start_matches(|c| c != 'P').to_owned(),
        });
    }
    if stderr.contains("open failed") {
        return Some(SshError::RemoteSocketMissing {
            host,
            socket: url.socket.clone(),
        });
    }
    for needle in [
        "Could not resolve hostname",
        "Connection refused",
        "Connection timed out",
        "No route to host",
        "Network is unreachable",
        "Connection closed",
    ] {
        if let Some(l) = line(needle) {
            return Some(SshError::Unreachable { host, detail: l });
        }
    }
    stderr
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty() && !l.starts_with("Warning: Permanently added"))
        .map(|l| SshError::Other {
            host,
            detail: l.trim().to_owned(),
        })
}

/// The private local socket for `url`: `$XDG_RUNTIME_DIR/blackbird/ssh-<hash>.sock` (or the
/// temporary directory), in a 0700 folder.
fn local_socket(url: &SshUrl) -> Result<PathBuf, Error> {
    use sha2::Digest;
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join("blackbird");
    std::fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
    }
    let digest = sha2::Sha256::digest(format!("{url}:{}", std::process::id()));
    let tag: String = digest[..6].iter().map(|b| format!("{b:02x}")).collect();
    Ok(dir.join(format!("ssh-{tag}.sock")))
}

/// The client's side of an SSH endpoint: one tunnel, opened on first use and again after
/// ssh exits.
pub(crate) struct SshTransport {
    url: SshUrl,
    identity: Option<String>,
    tunnel: async_lock::Mutex<Option<Tunnel>>,
}

/// How long ssh may take to connect and set up the forward.
pub(crate) const OPEN_WAIT: Duration = Duration::from_secs(15);

impl SshTransport {
    pub fn new(url: SshUrl, identity: Option<String>) -> Self {
        SshTransport {
            url,
            identity,
            tunnel: async_lock::Mutex::new(None),
        }
    }

    /// The local socket of a running tunnel, starting ssh if needed.
    pub async fn local(&self) -> Result<PathBuf, Error> {
        let mut t = self.tunnel.lock().await;
        if let Some(tunnel) = t.as_mut()
            && tunnel.alive()
        {
            return Ok(tunnel.local().to_owned());
        }
        if let Some(dead) = t.take() {
            tracing::warn!(target = %self.url, error = ?dead.diagnose(), "ssh tunnel exited");
        }
        let tunnel = Tunnel::open(&self.url, self.identity.as_deref(), OPEN_WAIT).await?;
        let local = tunnel.local().to_owned();
        *t = Some(tunnel);
        Ok(local)
    }

    /// A request over the tunnel failed: say why in ssh's terms when ssh did.
    pub async fn explain(&self, err: Error) -> Error {
        // ssh writes the channel error just after closing the forwarded connection.
        async_io::Timer::after(Duration::from_millis(60)).await;
        let mut t = self.tunnel.lock().await;
        let Some(tunnel) = t.as_mut() else { return err };
        let dead = !tunnel.alive();
        match tunnel.diagnose() {
            Some(e @ SshError::RemoteSocketMissing { .. }) => Error::Ssh(e),
            Some(e) if dead => Error::Ssh(e),
            _ => err,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url() -> SshUrl {
        SshUrl {
            user: Some("me".into()),
            host: "seedbox".into(),
            port: Some(2222),
            socket: "/home/me/.rtorrent/rpc.socket".into(),
        }
    }

    #[test]
    fn classifies_ssh_messages() {
        let u = url();
        let host = "seedbox".to_owned();
        assert_eq!(
            classify("Host key verification failed.\r\n", &u),
            Some(SshError::HostKeyUnknown { host: host.clone() })
        );
        assert_eq!(
            classify(
                "@@@@\n@    WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!     @\n",
                &u
            ),
            Some(SshError::HostKeyChanged { host: host.clone() })
        );
        assert!(matches!(
            classify("me@seedbox: Permission denied (publickey).\n", &u),
            Some(SshError::AuthFailed { detail, .. }) if detail == "Permission denied (publickey)."
        ));
        assert_eq!(
            classify(
                "channel 2: open failed: connect failed: No such file or directory\n",
                &u
            ),
            Some(SshError::RemoteSocketMissing {
                host: host.clone(),
                socket: u.socket.clone()
            })
        );
        assert!(matches!(
            classify(
                "ssh: Could not resolve hostname seedbox: Name or service not known\n",
                &u
            ),
            Some(SshError::Unreachable { .. })
        ));
        assert_eq!(classify("", &u), None);
    }

    #[test]
    fn lists_agent_keys() {
        let keys = parse_agent_keys(
            "ssh-ed25519 AAAAC3Nz me@laptop\nssh-rsa AAAAB3Nz\nThe agent has no identities.\n",
        );
        assert_eq!(keys.len(), 2);
        assert_eq!(keys[0].label, "me@laptop (ed25519)");
        assert_eq!(keys[0].line, "ssh-ed25519 AAAAC3Nz me@laptop");
        assert_eq!(keys[1].label, "rsa");
    }

    #[test]
    fn displays_as_its_url() {
        assert_eq!(
            url().to_string(),
            "ssh://me@seedbox:2222/home/me/.rtorrent/rpc.socket"
        );
    }
}
