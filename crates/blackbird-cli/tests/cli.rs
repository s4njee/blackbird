//! `blackbird-cli` end to end against the mock daemon, with a throwaway config file.

use std::process::{Command, Output};

use blackbird_testkit::mock::{MockConfig, MockServer};

/// The CLI with a clean environment: no connection settings under either name, and the
/// platform folders in a throwaway directory so the rename's folder migration (E33.1) never
/// touches the real ones.
fn command(home: &std::path::Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_blackbird-cli"));
    for name in ["CONFIG", "URL", "PASSWORD"] {
        cmd.env_remove(format!("BLACKBIRD_{name}"));
        cmd.env_remove(format!("RSTORRENT_{name}"));
    }
    cmd.env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_STATE_HOME", home.join("state"))
        .env("XDG_DATA_HOME", home.join("data"));
    cmd
}

fn cli(args: &[&str], config: &std::path::Path) -> Output {
    let home = config.parent().unwrap().join("home");
    command(&home)
        .args(args)
        .env("BLACKBIRD_CONFIG", config)
        .output()
        .unwrap()
}

fn ok(out: Output) -> String {
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn list_stats_version_with_url() {
    let mock = MockServer::start(MockConfig::default().with_torrents(500)).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("config.toml");
    let url = mock.endpoint().to_string();

    let version = ok(cli(&["--url", &url, "version"], &cfg));
    assert!(
        version.contains("rtorrent 0.15.7")
            && version.contains("Json")
            && version.contains("500 torrents"),
        "{version}"
    );

    let list = ok(cli(
        &[
            "--url",
            &url,
            "list",
            "--sort",
            "size",
            "--reverse",
            "--limit",
            "5",
        ],
        &cfg,
    ));
    assert!(
        list.starts_with("STATUS") && list.contains("5 of 500 torrents"),
        "{list}"
    );

    let json = ok(cli(&["--url", &url, "--json", "list"], &cfg));
    let rows: Vec<serde_json::Value> = json
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(rows.len(), 500);
    assert!(rows.iter().all(|r| r["hash"].as_str().unwrap().len() == 40));

    let stats: serde_json::Value =
        serde_json::from_str(&ok(cli(&["--url", &url, "--json", "stats"], &cfg))).unwrap();
    assert_eq!(stats["torrents"], 500);
    let by_status: u64 = stats["by_status"]
        .as_object()
        .unwrap()
        .values()
        .map(|v| v.as_u64().unwrap())
        .sum();
    assert_eq!(by_status, 500);

    let call = ok(cli(
        &[
            "--url",
            &url,
            "--protocol",
            "xml",
            "call",
            "view.size",
            "\"\"",
            "main",
        ],
        &cfg,
    ));
    assert_eq!(call.trim(), "500");
}

#[test]
fn add_magnet_and_bench() {
    let mock = MockServer::start(MockConfig::default().with_torrents(10)).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("config.toml");
    let url = mock.endpoint().to_string();
    let magnet = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=hello";
    ok(cli(
        &[
            "--url",
            &url,
            "add",
            magnet,
            "--label",
            "Linux ISOs",
            "--paused",
        ],
        &cfg,
    ));
    let sim = mock.sim();
    let t = sim
        .get("0123456789ABCDEF0123456789ABCDEF01234567")
        .expect("added");
    assert_eq!((t.custom1.as_str(), t.state), ("Linux ISOs", 0));
    drop(sim);
    let bench = ok(cli(
        &["--url", &url, "bench", "--fields", "25", "--repeat", "2"],
        &cfg,
    ));
    assert!(bench.contains("11 rows"), "{bench}");

    let bad = cli(&["--url", &url, "add", "/nonexistent.torrent"], &cfg);
    assert!(!bad.status.success());
}

#[test]
fn profiles_round_trip() {
    let mock = MockServer::start(MockConfig::default()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("config.toml");
    let url = mock.endpoint().to_string();

    ok(cli(
        &["profile", "add", "mock", &url, "--local", "--default"],
        &cfg,
    ));
    ok(cli(
        &["profile", "add", "other", "scgi://127.0.0.1:1"],
        &cfg,
    ));
    let listed = ok(cli(&["profile", "list"], &cfg));
    assert!(
        listed.contains("* mock") && listed.contains("  other"),
        "{listed}"
    );

    // The default profile is used when no --url/--profile is given.
    assert!(ok(cli(&["version"], &cfg)).contains("100 torrents"));
    assert!(ok(cli(&["profile", "test", "mock"], &cfg)).starts_with("ok: rtorrent 0.15.7"));

    let refused = cli(&["profile", "test", "other"], &cfg);
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("connection refused"));

    ok(cli(&["profile", "remove", "other"], &cfg));
    assert!(!ok(cli(&["profile", "list"], &cfg)).contains("other"));
    let text = std::fs::read_to_string(&cfg).unwrap();
    assert!(text.contains("local_filesystem = true"));

    let missing = cli(&["--profile", "nope", "list"], &cfg);
    assert!(String::from_utf8_lossy(&missing.stderr).contains("no profile named"));
}

#[test]
fn watch_runs_the_engine_and_summarises() {
    let mock = MockServer::start(MockConfig::default().with_torrents(300)).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("config.toml");
    let url = mock.endpoint().to_string();
    let out = ok(cli(&["--url", &url, "watch", "--duration", "3"], &cfg));
    assert!(out.contains("--- summary after 3 s ---"), "{out}");
    assert!(out.contains("torrents 300;"), "{out}");
    assert!(out.contains("counts match a full recount: true"), "{out}");
    assert!(
        out.lines().filter(|l| l.contains("rpc busy")).count() >= 2,
        "{out}"
    );
}

/// Upgrading from rstorrent (E33.1): the old config folder is copied to the new one on the
/// first run, and the old environment variables still work, with a warning.
#[cfg(target_os = "linux")]
#[test]
fn settings_from_rstorrent_carry_over() {
    let home = tempfile::tempdir().unwrap();
    let old = home.path().join("config/rstorrent/config.toml");
    let mut config = blackbird_core::Config::default();
    config.upsert(blackbird_core::Profile::new(
        "seedbox",
        "https://box.example/RPC2",
    ));
    config.save(&old).unwrap();

    let out = command(home.path())
        .args(["profile", "list"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(ok(out).contains("seedbox"));
    assert!(
        stderr.contains("copied") && stderr.contains("config/blackbird/desktop"),
        "{stderr}"
    );
    let new = home.path().join("config/blackbird/desktop/config.toml");
    assert_eq!(blackbird_core::Config::load(&new).unwrap(), config);
    assert!(old.exists(), "the old folder stays");

    // Second run: nothing left to copy.
    let out = command(home.path())
        .args(["profile", "list"])
        .output()
        .unwrap();
    assert!(!String::from_utf8_lossy(&out.stderr).contains("copied"));

    // An old variable is read under its new name.
    let elsewhere = home.path().join("elsewhere.toml");
    let mut other = blackbird_core::Config::default();
    other.upsert(blackbird_core::Profile::new(
        "laptop",
        "unix:///run/rtorrent/rpc.socket",
    ));
    other.save(&elsewhere).unwrap();
    let out = command(home.path())
        .args(["profile", "list"])
        .env("RSTORRENT_CONFIG", &elsewhere)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    let stdout = ok(out);
    assert!(
        stdout.contains("laptop") && !stdout.contains("seedbox"),
        "{stdout}"
    );
    assert!(
        stderr.contains("RSTORRENT_CONFIG is now BLACKBIRD_CONFIG"),
        "{stderr}"
    );
}
