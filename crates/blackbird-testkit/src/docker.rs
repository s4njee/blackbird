//! Lifecycle of the dockerized rtorrent 0.15 (`docker/rtorrent-0.15/compose.yaml`).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use rtorrent_rpc::{Client, Endpoint};

/// A running compose stack: rtorrent plus the socat (TCP), nginx (HTTP) and sshd sidecars.
pub struct Daemon {
    pub dir: PathBuf,
    pub unix: Endpoint,
    pub tcp: Endpoint,
    /// `http://127.0.0.1:<port>/RPC2`, basic auth `blackbird` / `blackbird-test`.
    pub http: String,
    /// The sshd sidecar's port (user `blackbird`, keys in `run/ssh`, E25.2).
    pub ssh_port: u16,
}

pub fn compose_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docker/rtorrent-0.15")
}

fn port(var: &str, default: u16) -> u16 {
    std::env::var(var)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

fn id(flag: &str) -> String {
    Command::new("id")
        .arg(flag)
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_owned())
        .unwrap_or_else(|| "1000".into())
}

impl Daemon {
    /// Describe the stack without starting it (for when it is already up).
    pub fn attach() -> Self {
        let dir = compose_dir()
            .canonicalize()
            .unwrap_or_else(|_| compose_dir());
        Daemon {
            unix: Endpoint::Unix(dir.join("run/socket/rpc.socket")),
            tcp: Endpoint::Tcp(format!("127.0.0.1:{}", port("BLACKBIRD_SCGI_PORT", 15000))),
            http: format!(
                "http://127.0.0.1:{}/RPC2",
                port("BLACKBIRD_HTTP_PORT", 18080)
            ),
            ssh_port: port("BLACKBIRD_SSH_PORT", 12222),
            dir,
        }
    }

    /// `docker compose up -d --build --wait`, then wait until rtorrent answers over SCGI.
    pub fn up() -> Result<Self> {
        let d = Self::attach();
        for sub in ["socket", "session", "downloads", "ssh"] {
            std::fs::create_dir_all(d.dir.join("run").join(sub))?;
        }
        d.compose(&["up", "-d", "--build", "--wait"])?;
        smol::block_on(d.wait_ready(Duration::from_secs(60)))?;
        Ok(d)
    }

    /// Stop the stack and delete the session (loaded torrents) and fixture payloads.
    pub fn down(&self) -> Result<()> {
        self.compose(&["down", "--remove-orphans"])?;
        let run = self.dir.join("run");
        for sub in ["session", "downloads", "socket", "ssh"] {
            let _ = std::fs::remove_dir_all(run.join(sub));
        }
        Ok(())
    }

    pub fn compose(&self, args: &[&str]) -> Result<()> {
        let status = Command::new("docker")
            .arg("compose")
            .args(args)
            .current_dir(&self.dir)
            .env("UID", id("-u"))
            .env("GID", id("-g"))
            .status()
            .context("running docker compose (is Docker installed?)")?;
        if !status.success() {
            bail!("docker compose {} failed: {status}", args.join(" "));
        }
        Ok(())
    }

    /// Poll `system.client_version` until it answers; returns the version.
    pub async fn wait_ready(&self, timeout: Duration) -> Result<String> {
        let deadline = Instant::now() + timeout;
        let client = Client::new(self.tcp.clone()).with_timeout(Duration::from_secs(2));
        loop {
            match client.call("system.client_version", vec![]).await {
                Ok(v) => return Ok(v.as_str().unwrap_or_default().to_owned()),
                Err(e) if Instant::now() > deadline => bail!("rtorrent did not become ready: {e}"),
                Err(_) => smol::Timer::after(Duration::from_millis(250)).await,
            };
        }
    }

    /// Host directory the daemon sees as `/downloads`.
    pub fn downloads_dir(&self) -> PathBuf {
        self.dir.join("run/downloads")
    }
}

/// Host pid of the test container's rtorrent, for CPU accounting in benchmarks. Resolved
/// through Docker (tini's child) so another rtorrent on the host is never picked up.
pub fn rtorrent_pid() -> Option<u32> {
    let run = |cmd: &mut Command| {
        cmd.output()
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| String::from_utf8(o.stdout).ok())
    };
    let id = run(Command::new("docker")
        .args(["compose", "ps", "-q", "rtorrent"])
        .current_dir(compose_dir()))?;
    let init = run(Command::new("docker").args(["inspect", "-f", "{{.State.Pid}}", id.trim()]))?;
    let init: u32 = init.trim().parse().ok()?;
    let children = std::fs::read_to_string(format!("/proc/{init}/task/{init}/children")).ok()?;
    children.split_whitespace().next()?.parse().ok()
}

/// User + system CPU seconds consumed so far by a process (Linux `/proc/<pid>/stat`).
pub fn cpu_seconds(pid: u32) -> Option<f64> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // Fields after the parenthesised command name; utime and stime are fields 14 and 15.
    let rest = &stat[stat.rfind(')')? + 2..];
    let f: Vec<&str> = rest.split_whitespace().collect();
    let ticks: f64 = f.get(11)?.parse::<f64>().ok()? + f.get(12)?.parse::<f64>().ok()?;
    Some(ticks / 100.0)
}
