//! The rtorrent Blackbird manages (plan E35.4, ADR-0014). The web server (`blackbird serve`)
//! normally runs it; the desktop app finds its socket, and when no server is installed it
//! can start the bundled rtorrent itself with the same generated config, so either can take
//! over later. The rc text matches the server's byte for byte (`docs/spec/managed-rtorrent.rc`).

use std::path::{Path, PathBuf};
use std::time::Duration;

/// Where the managed rtorrent lives: `$XDG_STATE_HOME/blackbird/rtorrent`, defaulting to
/// `~/.local/state` on every platform, as the server does.
pub fn dir() -> Option<PathBuf> {
    let state = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| dirs::home_dir().map(|h| h.join(".local/state")))?;
    Some(state.join(crate::legacy::NAME).join("rtorrent"))
}

/// The well-known DHT routers the managed rtorrent asks for its first nodes; the same list as
/// the server's `daemon.DHTBootstrapNodes`.
pub const DHT_BOOTSTRAP_NODES: [&str; 3] = [
    "router.bittorrent.com:6881",
    "dht.transmissionbt.com:6881",
    "router.utorrent.com:6881",
];

/// The managed rtorrent's RPC socket.
pub fn socket() -> Option<PathBuf> {
    dir().map(|d| d.join("rpc.socket"))
}

/// The name the desktop app gives the profile for Blackbird's own rtorrent.
pub const PROFILE_NAME: &str = "This computer";

/// The profile for Blackbird's own rtorrent (its Unix socket, files on this machine).
pub fn profile() -> Option<crate::profile::Profile> {
    let mut p = crate::profile::Profile::new(PROFILE_NAME, url(&socket()?));
    p.local_filesystem = true;
    Some(p)
}

fn url(socket: &Path) -> String {
    format!("unix://{}", socket.display())
}

/// Whether a profile's `url` is Blackbird's own rtorrent, which the desktop app starts (and
/// restarts) itself.
pub fn is_managed(url: &str) -> bool {
    socket().is_some_and(|s| url == self::url(&s))
}

/// Whether something answers on Blackbird's rtorrent socket.
pub fn is_running() -> bool {
    socket().is_some_and(|s| std::os::unix::net::UnixStream::connect(s).is_ok())
}

/// What [`ensure_running`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ensured {
    /// It was already answering (started earlier, by the desktop app or `blackbird serve`).
    Running,
    /// Started now, listening for peers on `port`; `moved_from` is the port it would have
    /// used, had another program not held it.
    Started {
        pid: u32,
        port: u16,
        moved_from: Option<u16>,
    },
}

/// The peer port Blackbird's rtorrent starts with, the BitTorrent default.
pub const DEFAULT_PORT: u16 = 51413;

/// The peer port chosen in place of a taken one, kept for the next start (U2.4).
fn port_file(dir: &Path) -> PathBuf {
    dir.join("port")
}

fn saved_port(dir: &Path) -> Option<u16> {
    std::fs::read_to_string(port_file(dir))
        .ok()?
        .trim()
        .parse()
        .ok()
        .filter(|p| *p > 0)
}

/// Whether rtorrent could listen on `port`: TCP for peers and UDP for DHT, on IPv4 and, where
/// the system has it, IPv6 (rtorrent listens on `[::]`).
pub fn port_free(port: u16) -> bool {
    use std::io::ErrorKind;
    use std::net::{Ipv4Addr, Ipv6Addr, TcpListener, UdpSocket};
    let v4 = TcpListener::bind((Ipv4Addr::UNSPECIFIED, port)).is_ok()
        && UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port)).is_ok();
    let in_use = |r: std::io::Result<()>| matches!(r, Err(e) if e.kind() == ErrorKind::AddrInUse);
    let v6 = !in_use(TcpListener::bind((Ipv6Addr::UNSPECIFIED, port)).map(drop))
        && !in_use(UdpSocket::bind((Ipv6Addr::UNSPECIFIED, port)).map(drop));
    v4 && v6
}

/// A free peer port: one the system hands out, checked for UDP and IPv6 too.
pub fn free_port() -> std::io::Result<u16> {
    for _ in 0..32 {
        let port = std::net::TcpListener::bind((std::net::Ipv4Addr::UNSPECIFIED, 0))?
            .local_addr()?
            .port();
        if port_free(port) {
            return Ok(port);
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AddrInUse,
        "no free port for rtorrent",
    ))
}

/// Make sure Blackbird's own rtorrent is running: nothing to do if its socket answers,
/// otherwise start the bundled one (backlog-prod U2.1, U4.1). An error says why it couldn't,
/// for the user.
pub fn ensure_running(wait: Duration) -> std::io::Result<Ensured> {
    use std::io::{Error, ErrorKind};
    if is_running() {
        return Ok(Ensured::Running);
    }
    let binary = find_binary().ok_or_else(|| {
        Error::new(
            ErrorKind::NotFound,
            "Blackbird's rtorrent isn't installed next to the app, and there is none on PATH",
        )
    })?;
    let mut managed = Managed::default_with(binary)
        .ok_or_else(|| Error::new(ErrorKind::NotFound, "no home folder"))?;
    // Another client (or another rtorrent) on the port would make rtorrent exit at once:
    // move to a free one and keep it (U2.4).
    let mut moved_from = None;
    if !port_free(managed.port) {
        let port = free_port()?;
        moved_from = Some(managed.port);
        managed.port = port;
        create_private_dir(&managed.dir)?;
        std::fs::write(port_file(&managed.dir), format!("{port}\n"))?;
    }
    match managed.start(wait) {
        Ok(pid) => Ok(Ensured::Started {
            pid,
            port: managed.port,
            moved_from,
        }),
        // Started by someone else meanwhile.
        Err(e) if e.kind() == ErrorKind::AlreadyExists => Ok(Ensured::Running),
        Err(e) => Err(e),
    }
}

/// The rtorrent to run: bundled next to this program (`../libexec/blackbird/rtorrent`, as
/// `make install` and the release archives lay it out, or `../Helpers/rtorrent` inside the
/// macOS app bundle), else `rtorrent` on `PATH`.
pub fn find_binary() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        let exe = exe.canonicalize().unwrap_or(exe);
        if let Some(found) = exe.parent().and_then(find_beside) {
            return Some(found);
        }
    }
    std::env::var_os("PATH").and_then(|path| {
        std::env::split_paths(&path)
            .map(|p| p.join("rtorrent"))
            .find(|p| p.is_file())
    })
}

/// The rtorrent bundled beside a program in `bin`, in either layout.
fn find_beside(bin: &Path) -> Option<PathBuf> {
    ["../libexec/blackbird/rtorrent", "../Helpers/rtorrent"]
        .iter()
        .map(|place| bin.join(place))
        .find(|p| p.is_file())
        .map(|p| p.canonicalize().unwrap_or(p))
}

/// Settings for a managed rtorrent; the defaults match the server's `[rtorrent]` defaults.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Managed {
    pub binary: PathBuf,
    pub dir: PathBuf,
    pub downloads: PathBuf,
    pub port: u16,
    pub dht: bool,
    pub pex: bool,
    /// Listen on IPv4 (0.0.0.0) rather than rtorrent's default `[::]`: on macOS a socket on
    /// `[::]` accepts only IPv6, so IPv4 peers couldn't connect in. Set there.
    pub ipv4_only: bool,
}

impl Managed {
    /// The default managed rtorrent: downloads to `~/Downloads`, port 51413, DHT and PeX on.
    pub fn default_with(binary: PathBuf) -> Option<Managed> {
        Some(Managed {
            binary,
            dir: dir()?,
            downloads: dirs::home_dir()?.join("Downloads"),
            port: dir().and_then(|d| saved_port(&d)).unwrap_or(DEFAULT_PORT),
            dht: true,
            pex: true,
            ipv4_only: cfg!(target_os = "macos"),
        })
    }

    pub fn socket(&self) -> PathBuf {
        self.dir.join("rpc.socket")
    }

    /// The generated `rtorrent.rc`, identical to the server's (`internal/daemon` `Config.RC`).
    pub fn rc(&self) -> String {
        let on = |b: bool, yes: &str, no: &str| if b { yes } else { no }.to_owned();
        let mut lines = vec![
            "# Generated by Blackbird at every start (ADR-0014); edits are overwritten.".to_owned(),
            "# Put your own settings in custom.rc next to this file: it is imported last."
                .to_owned(),
            "system.daemon.set = true".to_owned(),
            format!("session.path.set = {}", quote(&self.dir.join("session"))),
            "session.use_lock.set = yes".to_owned(),
            format!("directory.default.set = {}", quote(&self.downloads)),
            format!("network.scgi.open_local = {}", quote(&self.socket())),
            "network.xmlrpc.size_limit.set = 64M".to_owned(),
            format!("network.port_range.set = {0}-{0}", self.port),
            "network.port_random.set = no".to_owned(),
        ];
        if self.ipv4_only {
            lines.push("# macOS: a socket on [::] takes only IPv6; listen on IPv4 so IPv4 peers can connect.".to_owned());
            lines.push("network.bind_address.set = 0.0.0.0".to_owned());
        }
        lines.extend([
            format!("dht.mode.set = {}", on(self.dht, "on", "disable")),
            format!("dht.port.set = {}", self.port),
        ]);
        if self.dht {
            // DHT starts after the rc is read, so `dht.add_node` here would fail: ask the
            // routers once it is up, and hourly in case the network wasn't.
            lines.push(
                "# Bootstrap DHT: a magnet link without trackers finds no peers otherwise."
                    .to_owned(),
            );
            for (i, node) in DHT_BOOTSTRAP_NODES.iter().enumerate() {
                lines.push(format!(
                    "schedule2 = dht_bootstrap_{}, 10, 3600, \"dht.add_node = {node}\"",
                    i + 1
                ));
            }
        }
        lines.extend([
            format!("protocol.pex.set = {}", on(self.pex, "yes", "no")),
            "trackers.use_udp.set = yes".to_owned(),
            "encoding.add = utf8".to_owned(),
            "# Settings changed in Blackbird, saved for the next start.".to_owned(),
            format!("try_import = {}", quote(&self.dir.join("settings.rc"))),
            format!("try_import = {}", quote(&self.dir.join("custom.rc"))),
        ]);
        lines.join("\n") + "\n"
    }

    /// Starts rtorrent in the background, detached from this program so it keeps running
    /// after the desktop app quits (`blackbird serve` adopts the session later). Returns once
    /// its socket exists, or an error naming rtorrent's last log line.
    pub fn start(&self, wait: Duration) -> std::io::Result<u32> {
        use std::io::{Error, ErrorKind};
        if std::os::unix::net::UnixStream::connect(self.socket()).is_ok() {
            return Err(Error::new(
                ErrorKind::AlreadyExists,
                "Blackbird's rtorrent is already running",
            ));
        }
        create_private_dir(&self.dir)?;
        create_private_dir(&self.dir.join("session"))?;
        std::fs::create_dir_all(&self.downloads)?;
        write_private(&self.dir.join("rtorrent.rc"), self.rc().as_bytes())?;
        let _ = std::fs::remove_file(self.socket());
        let log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join("rtorrent.log"))?;
        let binary = self.runnable_binary()?;
        let mut command = std::process::Command::new(&binary);
        command
            .arg("-n")
            .arg("-o")
            .arg(format!("import={}", self.dir.join("rtorrent.rc").display()))
            .current_dir(&self.dir)
            .env("HOME", &self.dir)
            .stdin(std::process::Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log);
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let mut child = command.spawn()?;
        let pid = child.id();
        let deadline = std::time::Instant::now() + wait;
        while std::time::Instant::now() < deadline {
            if let Some(status) = child.try_wait()? {
                return Err(Error::other(format!(
                    "rtorrent exited ({status}): {}",
                    last_log_line(&self.dir.join("rtorrent.log"))
                )));
            }
            if std::os::unix::net::UnixStream::connect(self.socket()).is_ok() {
                // Reap it in the background if it exits while we run; it outlives us otherwise.
                std::thread::spawn(move || child.wait());
                return Ok(pid);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Err(Error::new(
            ErrorKind::TimedOut,
            "rtorrent started but its socket didn't appear",
        ))
    }
}

impl Managed {
    /// The rtorrent to run. Inside an AppImage the bundled one lives in a mount that goes
    /// away when the app quits, and rtorrent outlives the app: run a copy kept in `dir`,
    /// refreshed when the bundled one changes.
    fn runnable_binary(&self) -> std::io::Result<PathBuf> {
        let inside = std::env::var_os("APPDIR")
            .map(PathBuf::from)
            .is_some_and(|app| self.binary.starts_with(app));
        if !inside {
            return Ok(self.binary.clone());
        }
        let copy = self.dir.join("bin").join("rtorrent");
        let same = |a: &Path, b: &Path| match (std::fs::read(a), std::fs::read(b)) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        };
        if !same(&self.binary, &copy) {
            create_private_dir(&self.dir.join("bin"))?;
            let partial = copy.with_extension("partial");
            std::fs::copy(&self.binary, &partial)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&partial, std::fs::Permissions::from_mode(0o755))?;
            }
            std::fs::rename(&partial, &copy)?;
        }
        Ok(copy)
    }
}

/// rc quoting, as the server does it.
fn quote(path: &Path) -> String {
    let s = path.display().to_string();
    if s.contains([' ', '\t', '"', '\\', ',', ';']) {
        format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        s
    }
}

fn create_private_dir(path: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn write_private(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("rc.tmp");
    std::fs::write(&tmp, data)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(tmp, path)
}

fn last_log_line(path: &Path) -> String {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("no message")
        .trim_start_matches("rtorrent: ")
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// rtorrent is found beside the program in an installed prefix and in the macOS bundle.
    #[test]
    fn finds_bundled_rtorrent_in_both_layouts() {
        let root = tempfile::tempdir().unwrap();
        let place = |rel: &str| {
            let p = root.path().join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, "").unwrap();
            p.canonicalize().unwrap()
        };
        for bin in [
            "prefix/bin",
            "Blackbird.app/Contents/MacOS",
            "elsewhere/bin",
        ] {
            std::fs::create_dir_all(root.path().join(bin)).unwrap();
        }
        let prefix = place("prefix/libexec/blackbird/rtorrent");
        assert_eq!(find_beside(&root.path().join("prefix/bin")), Some(prefix));
        let app = place("Blackbird.app/Contents/Helpers/rtorrent");
        assert_eq!(
            find_beside(&root.path().join("Blackbird.app/Contents/MacOS")),
            Some(app)
        );
        assert_eq!(find_beside(&root.path().join("elsewhere/bin")), None);
    }

    /// The desktop app's profile for Blackbird's own rtorrent is recognised as such, and no
    /// other address is.
    #[test]
    fn managed_profile() {
        let Some(p) = profile() else { return };
        assert_eq!(p.name, PROFILE_NAME);
        assert!(p.local_filesystem);
        assert!(is_managed(&p.url));
        assert!(!is_managed("unix:///run/rtorrent/rpc.socket"));
        assert!(!is_managed(&format!("{}x", p.url)));
    }

    /// DHT is on and bootstraps from every router, after it has started.
    #[test]
    fn dht_bootstraps() {
        let rc = Managed::default_with(PathBuf::from("/usr/bin/rtorrent")).map(|m| m.rc());
        let Some(rc) = rc else { return };
        assert!(rc.contains("\ndht.mode.set = on\n"));
        for node in DHT_BOOTSTRAP_NODES {
            assert!(
                rc.contains(&format!("\"dht.add_node = {node}\"\n")),
                "{node}"
            );
        }
        assert!(
            !rc.lines().any(|l| l.starts_with("dht.add_node")),
            "fatal before DHT starts"
        );
    }

    /// A taken port is seen as taken, and a free one found instead.
    #[test]
    fn ports() {
        let held = std::net::TcpListener::bind(("0.0.0.0", 0)).unwrap();
        let port = held.local_addr().unwrap().port();
        assert!(!port_free(port));
        let free = free_port().unwrap();
        assert_ne!(free, port);
        assert!(port_free(free));
        let dir = std::env::temp_dir().join(format!("bb-port-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(saved_port(&dir), None);
        std::fs::write(port_file(&dir), "50123\n").unwrap();
        assert_eq!(saved_port(&dir), Some(50123));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The same rc as the server writes, checked against the shared golden file.
    #[test]
    fn rc_matches_the_server() {
        let m = Managed {
            binary: "/usr/libexec/blackbird/rtorrent".into(),
            dir: "/STATE/blackbird/rtorrent".into(),
            downloads: "/HOME/My Downloads".into(),
            port: 51413,
            dht: true,
            pex: false,
            ipv4_only: false,
        };
        let golden = include_str!("../../../docs/spec/managed-rtorrent.rc");
        assert_eq!(m.rc(), golden);
        let mac = Managed {
            ipv4_only: true,
            ..m
        };
        assert!(mac.rc().contains("\nnetwork.bind_address.set = 0.0.0.0\n"));
    }
}
