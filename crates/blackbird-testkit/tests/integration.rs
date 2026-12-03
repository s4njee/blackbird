//! Integration tests against the dockerized rtorrent 0.15 (plan E0.2).
//!
//! `cargo test -p blackbird-testkit --features integration --test integration`
//! starts the compose stack, runs every check, and tears it down. Set
//! `BLACKBIRD_KEEP_DAEMON=1` to leave it running (and reuse a running one).
//!
//! This is a `harness = false` test so the daemon starts once and stops after all checks.

use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, ensure};
use blackbird_testkit::docker::Daemon;
use blackbird_testkit::fixtures::{self, GenConfig, Scenario};
use rtorrent_rpc::{Call, Client, Error, Protocol, Value};

type Check = fn(&Daemon) -> Result<()>;

fn main() {
    let keep = std::env::var_os("BLACKBIRD_KEEP_DAEMON").is_some();
    let daemon = match Daemon::up() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("could not start the rtorrent container: {e:#}");
            std::process::exit(1);
        }
    };
    let checks: &[(&str, Check)] = &[
        ("version_over_every_transport", version_over_every_transport),
        ("detects_json_rpc", detects_json_rpc),
        ("fault_codes_match_the_mock", fault_codes_match_the_mock),
        ("http_sidecar_requires_auth", http_sidecar_requires_auth),
        (
            "fixtures_land_in_their_scenarios",
            fixtures_land_in_their_scenarios,
        ),
        ("custom_active_view", custom_active_view),
        ("scgi_over_ssh", scgi_over_ssh),
    ];
    let mut failed = 0;
    for (name, check) in checks {
        let start = Instant::now();
        match check(&daemon) {
            Ok(()) => println!("test {name} ... ok ({:.1?})", start.elapsed()),
            Err(e) => {
                failed += 1;
                println!("test {name} ... FAILED\n    {e:#}");
            }
        }
    }
    if !keep && let Err(e) = daemon.down() {
        eprintln!("warning: tearing down the container failed: {e:#}");
    }
    println!(
        "\ntest result: {}. {} passed; {failed} failed",
        if failed == 0 { "ok" } else { "FAILED" },
        checks.len() - failed
    );
    std::process::exit(if failed == 0 { 0 } else { 1 });
}

fn s(v: &str) -> Value {
    Value::from(v)
}

fn version_over_every_transport(d: &Daemon) -> Result<()> {
    smol::block_on(async {
        for ep in [d.unix.clone(), d.tcp.clone()] {
            for proto in [Protocol::Xml, Protocol::Json] {
                let v = Client::new(ep.clone())
                    .with_protocol(proto)
                    .call("system.client_version", vec![])
                    .await?;
                let v = v.as_str().unwrap_or_default();
                ensure!(
                    v.starts_with("0.15."),
                    "{ep} {proto:?}: unexpected version {v:?}"
                );
            }
        }
        println!(
            "    rtorrent {}",
            Client::new(d.tcp.clone())
                .call("system.client_version", vec![])
                .await?
                .as_str()
                .unwrap_or("?")
        );
        Ok(())
    })
}

fn detects_json_rpc(d: &Daemon) -> Result<()> {
    let proto = smol::block_on(Client::new(d.unix.clone()).detect_protocol())?;
    ensure!(
        proto == Protocol::Json,
        "0.15.7 supports JSON-RPC, detected {proto:?}"
    );
    Ok(())
}

/// The mock reproduces these exact codes; if rtorrent changes them, both must change.
fn fault_codes_match_the_mock(d: &Daemon) -> Result<()> {
    smol::block_on(async {
        let unknown_hash = "0000000000000000000000000000000000000000";
        for (proto, bad_hash, no_method) in [
            (Protocol::Xml, -500, -506),
            (Protocol::Json, -32602, -32601),
        ] {
            let c = Client::new(d.unix.clone()).with_protocol(proto);
            let out = c
                .multicall(&[
                    Call::new("d.name", vec![s(unknown_hash)]),
                    Call::new("no.such.method", vec![]),
                ])
                .await?;
            match &out[0] {
                Err(Error::Fault { code, message })
                    if *code == bad_hash && message.contains("info-hash not found") => {}
                other => return Err(anyhow!("{proto:?} unknown hash: {other:?}")),
            }
            match &out[1] {
                Err(Error::Fault { code, .. }) if *code == no_method => {}
                other => return Err(anyhow!("{proto:?} unknown method: {other:?}")),
            }
        }
        Ok(())
    })
}

/// The client's HTTP transport through the nginx sidecar (`/RPC2`, basic auth).
fn http_sidecar_requires_auth(d: &Daemon) -> Result<()> {
    let ep: rtorrent_rpc::Endpoint = d.http.parse()?;
    smol::block_on(async {
        let anonymous = Client::new(ep.clone())
            .call("system.client_version", vec![])
            .await;
        ensure!(
            matches!(anonymous, Err(Error::Status(401))),
            "expected 401, got {anonymous:?}"
        );
        let c = Client::builder(ep)
            .basic_auth("blackbird", "blackbird-test")
            .build();
        ensure!(
            c.detect_protocol().await? == Protocol::Json,
            "JSON-RPC through nginx"
        );
        for proto in [Protocol::Xml, Protocol::Json] {
            let c = c.clone().with_protocol(proto);
            let v = c.call("system.client_version", vec![]).await?;
            ensure!(
                v.as_str().is_some_and(|v| v.starts_with("0.15.")),
                "{proto:?}: {v:?}"
            );
            c.multicall(&[
                Call::new("system.client_version", vec![]),
                Call::new("view.size", vec![s(""), s("main")]),
            ])
            .await?
            .into_iter()
            .collect::<Result<Vec<_>, _>>()?;
        }
        Ok(())
    })
}

fn fixtures_land_in_their_scenarios(d: &Daemon) -> Result<()> {
    let out = d.downloads_dir().join("it-fixtures");
    let m = fixtures::generate(&GenConfig {
        count: 300,
        seed: 42,
        out: out.clone(),
        max_pieces: 3,
    })?;
    let client = Client::new(d.unix.clone());
    smol::block_on(async {
        let report = fixtures::load(
            &client,
            &out.join("manifest.json"),
            "/downloads/it-fixtures/data",
            100,
            |_, _| {},
        )
        .await?;
        ensure!(report.loaded == 300 && report.failed == 0, "{report:?}");
        // Give rtorrent a moment to open and resume the started ones.
        smol::Timer::after(Duration::from_secs(2)).await;
        let rows = client
            .call(
                "d.multicall2",
                vec![
                    s(""),
                    s("main"),
                    s("d.hash="),
                    s("d.state="),
                    s("d.is_open="),
                    s("d.is_active="),
                    s("d.complete="),
                    s("d.message="),
                    s("d.custom=rstorrent.queued"),
                    s("d.custom1="),
                ],
            )
            .await?
            .into_array()
            .context("rows")?;
        let by_hash: std::collections::HashMap<String, Vec<Value>> = rows
            .into_iter()
            .filter_map(|r| r.into_array())
            .map(|r| (r[0].as_str().unwrap_or_default().to_owned(), r))
            .collect();
        for e in &m.torrents {
            let r = by_hash
                .get(&e.hash)
                .with_context(|| format!("{} not loaded", e.hash))?;
            let int = |i: usize| r[i].as_i64().unwrap_or(-1);
            let (state, open, active, complete) = (int(1), int(2), int(3), int(4));
            ensure!(
                r[5].as_str() == Some(""),
                "{:?}: unexpected message {:?}",
                e.scenario,
                r[5]
            );
            ensure!(
                r[7].as_str() == Some(e.category.as_str()),
                "category not applied to {}",
                e.hash
            );
            let ok = match e.scenario {
                Scenario::Seeding => state == 1 && active == 1 && complete == 1,
                Scenario::Downloading => state == 1 && active == 1 && complete == 0,
                Scenario::Paused => state == 1 && open == 1 && active == 0,
                // F5: closed torrents report complete=0 even with full data.
                Scenario::StoppedComplete | Scenario::Stopped => state == 0 && open == 0,
                Scenario::Queued => state == 0 && r[6].as_str() == Some("1"),
                // F6: a storage error at start is silent: no message, and the torrent looks
                // exactly like a paused one (state=1, open=1, active=0).
                Scenario::Errored => state == 1 && active == 0,
            };
            ensure!(
                ok,
                "{:?} {} landed as state={state} open={open} active={active} complete={complete}",
                e.scenario,
                e.hash
            );
        }
        Ok(())
    })
}

fn custom_active_view(d: &Daemon) -> Result<()> {
    let client = Client::new(d.unix.clone()).with_protocol(Protocol::Json);
    smol::block_on(async {
        let _ = client
            .call("view.add", vec![s(""), s("rstorrent_it")])
            .await;
        client
            .call("view.filter", vec![s(""), s("rstorrent_it"), s("d.state=")])
            .await?;
        client
            .call("view.filter_all", vec![s(""), s("rstorrent_it")])
            .await?;
        let started = client
            .call("d.multicall2", vec![s(""), s("started"), s("d.hash=")])
            .await?;
        ensure!(
            started.as_array().is_some_and(|a| !a.is_empty()),
            "needs started torrents (run after the fixtures check)"
        );
        let size = client
            .call("view.size", vec![s(""), s("rstorrent_it")])
            .await?;
        ensure!(
            size.as_i64() == Some(started.as_array().map_or(0, |a| a.len()) as i64),
            "view.size {size:?} != started"
        );
        // The rc-file form evaluates false over RPC (S2).
        client
            .call(
                "view.filter",
                vec![s(""), s("rstorrent_it"), s("((d.state))")],
            )
            .await?;
        client
            .call("view.filter_all", vec![s(""), s("rstorrent_it")])
            .await?;
        let size = client
            .call("view.size", vec![s(""), s("rstorrent_it")])
            .await?;
        ensure!(
            size.as_i64() == Some(0),
            "((cmd)) filter unexpectedly matched {size:?}"
        );
        Ok(())
    })
}

/// SCGI over SSH (E25.2): a managed `ssh -L` tunnel to the sshd sidecar reaches rtorrent's
/// socket, and ssh's failures come back as clear errors.
fn scgi_over_ssh(d: &Daemon) -> Result<()> {
    use rtorrent_rpc::ssh::SshError;
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    let keys = d.dir.join("run/ssh");
    let key = keys.join("id_ed25519");
    let other = keys.join("other_ed25519");
    for k in [&key, &other] {
        if !k.exists() {
            let ok = Command::new("ssh-keygen")
                .args(["-q", "-t", "ed25519", "-N", "", "-f"])
                .arg(k)
                .status()?
                .success();
            ensure!(ok, "ssh-keygen failed");
        }
    }
    std::fs::copy(keys.join("id_ed25519.pub"), keys.join("authorized_keys"))?;
    // The sidecar's host key, as the user would have accepted it.
    let deadline = Instant::now() + Duration::from_secs(30);
    let scan = loop {
        let out = Command::new("ssh-keyscan")
            .args(["-p", &d.ssh_port.to_string(), "-t", "ed25519", "127.0.0.1"])
            .output()?;
        if !out.stdout.is_empty() {
            break out.stdout;
        }
        ensure!(Instant::now() < deadline, "sshd didn't answer ssh-keyscan");
        std::thread::sleep(Duration::from_millis(500));
    };
    std::fs::write(keys.join("known_hosts"), &scan)?;
    std::fs::write(keys.join("empty_known_hosts"), "")?;
    // An ssh with this test's key and known hosts, instead of the user's ~/.ssh.
    let wrapper = |name: &str, identity: &std::path::Path, known: &str| -> Result<String> {
        let path = keys.join(name);
        std::fs::write(
            &path,
            format!(
                "#!/bin/sh\nexec ssh -F /dev/null -i {} -o IdentitiesOnly=yes -o IdentityAgent=none -o UserKnownHostsFile={} \"$@\"\n",
                identity.display(),
                keys.join(known).display()
            ),
        )?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
        Ok(path.to_string_lossy().into_owned())
    };
    let good = wrapper("ssh-good", &key, "known_hosts")?;
    let stranger = wrapper("ssh-unknown-host", &key, "empty_known_hosts")?;
    let refused = wrapper("ssh-wrong-key", &other, "known_hosts")?;
    let url = |socket: &str| -> Result<rtorrent_rpc::Endpoint> {
        Ok(format!("ssh://blackbird@127.0.0.1:{}{socket}", d.ssh_port).parse()?)
    };
    let call = |ssh: &str, ep: rtorrent_rpc::Endpoint| -> Result<Value, Error> {
        // SAFETY: the checks run one at a time on the main thread; nothing else reads it.
        unsafe { std::env::set_var("BLACKBIRD_SSH", ssh) };
        smol::block_on(Client::new(ep).call("system.client_version", vec![]))
    };

    let started = Instant::now();
    let v = call(&good, url("/run/rtorrent/rpc.socket")?)?;
    let v = v.as_str().unwrap_or_default().to_owned();
    ensure!(v.starts_with("0.15."), "unexpected version {v:?}");
    println!(
        "    rtorrent {v} over ssh in {:.0?} (tunnel included)",
        started.elapsed()
    );

    match call(&good, url("/run/rtorrent/nope.socket")?) {
        Err(Error::Ssh(SshError::RemoteSocketMissing { socket, .. })) => {
            ensure!(socket == "/run/rtorrent/nope.socket", "{socket}")
        }
        other => {
            return Err(anyhow!(
                "missing socket: expected RemoteSocketMissing, got {other:?}"
            ));
        }
    }
    match call(&stranger, url("/run/rtorrent/rpc.socket")?) {
        Err(Error::Ssh(SshError::HostKeyUnknown { .. })) => {}
        other => {
            return Err(anyhow!(
                "unknown host: expected HostKeyUnknown, got {other:?}"
            ));
        }
    }
    match call(&refused, url("/run/rtorrent/rpc.socket")?) {
        Err(Error::Ssh(SshError::AuthFailed { .. })) => {}
        other => return Err(anyhow!("wrong key: expected AuthFailed, got {other:?}")),
    }
    unsafe { std::env::remove_var("BLACKBIRD_SSH") };
    Ok(())
}
