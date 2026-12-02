//! The desktop app starting Blackbird's rtorrent when no server runs it (E35.4), against the
//! real binary: `BLACKBIRD_RTORRENT`, the one `make` builds into `dist/`, or skipped.

use std::path::PathBuf;
use std::time::Duration;

use blackbird_core::managed::Managed;
use blackbird_core::{Profile, test_connection};

fn rtorrent() -> Option<PathBuf> {
    std::env::var_os("BLACKBIRD_RTORRENT")
        .map(PathBuf::from)
        .into_iter()
        .chain([PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../dist/libexec/blackbird/rtorrent"
        ))])
        .find(|p| p.is_file())
}

#[test]
fn desktop_starts_and_connects_to_the_managed_rtorrent() {
    let Some(binary) = rtorrent() else {
        eprintln!("skipped: no rtorrent (run `make rtorrent` or set BLACKBIRD_RTORRENT)");
        return;
    };
    // Short: Unix socket paths are limited.
    let base = tempfile::Builder::new()
        .prefix("bb")
        .tempdir_in("/tmp")
        .unwrap();
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let managed = Managed {
        binary,
        dir: base.path().join("rt"),
        downloads: base.path().join("dl"),
        port,
        dht: false,
        pex: false,
        ipv4_only: cfg!(target_os = "macos"),
    };
    let pid = managed
        .start(Duration::from_secs(15))
        .expect("start rtorrent");
    let stop = scopeguard(pid);

    // A second start sees it running.
    assert_eq!(
        managed.start(Duration::from_secs(1)).unwrap_err().kind(),
        std::io::ErrorKind::AlreadyExists
    );
    let mode = std::fs::metadata(&managed.dir).unwrap();
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(
        mode.permissions().mode() & 0o777,
        0o700,
        "socket folder is private"
    );

    let profile = Profile {
        local_filesystem: true,
        ..Profile::new(
            "blackbird",
            format!("unix://{}", managed.socket().display()),
        )
    };
    let report = smol::block_on(test_connection(&profile, None)).expect("connect");
    assert!(
        report.client_version.starts_with("0.15"),
        "{}",
        report.client_version
    );
    assert_eq!(report.torrents, 0);
    drop(stop);
}

/// Stops rtorrent when the test ends, passing or not.
struct Stop(u32);
impl Drop for Stop {
    fn drop(&mut self) {
        let _ = std::process::Command::new("kill")
            .arg(self.0.to_string())
            .status();
    }
}
fn scopeguard(pid: u32) -> Stop {
    Stop(pid)
}
