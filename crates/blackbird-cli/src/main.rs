//! `blackbird-cli`: a headless rtorrent client for debugging and scripting (plan E1.7).

mod watch;

use std::io::{BufWriter, Read, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use blackbird_core::profile::KeyringStore;
use blackbird_core::{Config, Profile, ProtocolPreference, SecretStore, connect, detect_sockets};
use clap::{Args, Parser, Subcommand, ValueEnum};
use rtorrent_rpc::cmd::{self, DownloadField, LoadOption};
use rtorrent_rpc::rows;
use rtorrent_rpc::{Client, Value, jsonrpc};

use blackbird_core::format::{bytes, rate};
use blackbird_core::status::{self, Inputs, Status};

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[command(flatten)]
    conn: ConnArgs,
    /// Print JSON instead of tables.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Args)]
pub(crate) struct ConnArgs {
    /// rtorrent endpoint (unix:///path, scgi://host:port, http(s)://host/RPC2). Overrides --profile.
    #[arg(long, env = "BLACKBIRD_URL", global = true)]
    url: Option<String>,
    /// Profile from the config file (default: the config's default profile).
    #[arg(long, short = 'p', global = true)]
    profile: Option<String>,
    /// Config file.
    #[arg(long, env = "BLACKBIRD_CONFIG", global = true)]
    config: Option<PathBuf>,
    /// HTTP basic-auth user (with --url).
    #[arg(long, global = true)]
    user: Option<String>,
    /// HTTP password; otherwise taken from the keyring.
    #[arg(
        long,
        env = "BLACKBIRD_PASSWORD",
        hide_env_values = true,
        global = true
    )]
    password: Option<String>,
    #[arg(long, value_enum, global = true)]
    protocol: Option<Proto>,
    /// Per-request timeout in seconds.
    #[arg(long, default_value_t = 30, global = true)]
    pub(crate) timeout: u64,
}

#[derive(Clone, Copy, ValueEnum)]
enum Proto {
    Auto,
    Xml,
    Json,
}

#[derive(Subcommand)]
enum Command {
    /// Connect and report the daemon's version, protocol, latency and torrent count.
    Version,
    /// List torrents.
    List {
        /// rtorrent view (main, started, stopped, complete, incomplete, seeding, leeching…).
        #[arg(long, default_value = "main")]
        view: String,
        #[arg(long, value_enum, default_value_t = SortKey::Name)]
        sort: SortKey,
        #[arg(long)]
        reverse: bool,
        /// Only the first N rows after sorting.
        #[arg(long)]
        limit: Option<usize>,
    },
    /// Global transfer statistics and torrent counts by status.
    Stats,
    /// Add .torrent files, magnet links or URLs.
    Add {
        #[arg(required = true)]
        sources: Vec<String>,
        /// Save directory (as the daemon sees it).
        #[arg(long)]
        dir: Option<String>,
        /// Category (ruTorrent label).
        #[arg(long)]
        label: Option<String>,
        /// Add without starting.
        #[arg(long)]
        paused: bool,
    },
    /// Call one RPC method. Arguments are parsed as JSON when possible (`1`, `["a"]`),
    /// otherwise passed as strings. Remember the leading target (`""`) for d.* commands.
    Call { method: String, args: Vec<String> },
    /// Benchmark polling: d.multicall2 over `main` with the first N download fields.
    Bench {
        #[arg(long, default_value_t = 10)]
        fields: usize,
        #[arg(long, default_value_t = 5)]
        repeat: usize,
    },
    /// Run the polling engine and print what changes, with client CPU and daemon load.
    Watch {
        /// Stop after this many seconds (default: run until interrupted).
        #[arg(long)]
        duration: Option<u64>,
        /// Only print the final summary.
        #[arg(long)]
        quiet: bool,
    },
    /// Manage connection profiles.
    #[command(subcommand)]
    Profile(ProfileCmd),
}

#[derive(Clone, Copy, ValueEnum)]
enum SortKey {
    Name,
    Size,
    Progress,
    Down,
    Up,
    Ratio,
    Added,
    Status,
}

#[derive(Subcommand)]
enum ProfileCmd {
    /// List profiles.
    List,
    /// Add or replace a profile. The password (if any) is read from stdin and stored in the keyring.
    Add {
        name: String,
        url: String,
        #[arg(long)]
        user: Option<String>,
        #[arg(long, value_enum, default_value_t = Proto::Auto)]
        protocol: Proto,
        /// The daemon's files are on this machine.
        #[arg(long)]
        local: bool,
        /// Pin this HTTPS certificate fingerprint (SHA-256).
        #[arg(long)]
        fingerprint: Option<String>,
        /// Read the password from stdin.
        #[arg(long)]
        password_stdin: bool,
        /// Make it the default profile.
        #[arg(long)]
        default: bool,
    },
    /// Remove a profile and its stored password.
    Remove { name: String },
    /// Test a profile's connection.
    Test { name: Option<String> },
    /// Show rtorrent sockets found on this machine.
    Detect,
}

fn main() -> Result<()> {
    // Settings made under the old name (E33.1), before the environment is parsed.
    for message in blackbird_core::legacy::start() {
        eprintln!("blackbird-cli: {message}");
    }
    let cli = Cli::parse();
    smol::block_on(run(cli))
}

fn config_path(conn: &ConnArgs) -> PathBuf {
    conn.config.clone().unwrap_or_else(Config::default_path)
}

/// The profile to use: `--url` (ad hoc) or a named/default profile from the config.
pub(crate) fn resolve_profile(conn: &ConnArgs) -> Result<Profile> {
    let mut profile = match &conn.url {
        Some(url) => Profile {
            user: conn.user.clone(),
            ..Profile::new("command line", url)
        },
        None => {
            let cfg = Config::load(&config_path(conn))?;
            let p = match &conn.profile {
                Some(name) => cfg
                    .profile(name)
                    .with_context(|| format!("no profile named {name:?}"))?,
                None => cfg
                    .active_profile()
                    .context("no --url given and no profiles configured (see `profile add`)")?,
            };
            p.clone()
        }
    };
    if let Some(proto) = conn.protocol {
        profile.protocol = preference(proto);
    }
    Ok(profile)
}

fn preference(p: Proto) -> ProtocolPreference {
    match p {
        Proto::Auto => ProtocolPreference::Auto,
        Proto::Xml => ProtocolPreference::Xml,
        Proto::Json => ProtocolPreference::Json,
    }
}

pub(crate) fn password_for(conn: &ConnArgs, profile: &Profile) -> Option<String> {
    if conn.password.is_some() || profile.user.is_none() {
        return conn.password.clone();
    }
    KeyringStore.get(&profile.name).unwrap_or_else(|e| {
        eprintln!("warning: {e}");
        None
    })
}

async fn open(conn: &ConnArgs) -> Result<(Client, blackbird_core::ConnectionReport)> {
    let profile = resolve_profile(conn)?;
    let password = password_for(conn, &profile);
    Ok(connect(
        &profile,
        password.as_deref(),
        Duration::from_secs(conn.timeout),
    )
    .await?)
}

async fn run(cli: Cli) -> Result<()> {
    if let Command::Profile(cmd) = cli.command {
        return profile_cmd(&cli.conn, cmd, cli.json).await;
    }
    if let Command::Watch { duration, quiet } = cli.command {
        return watch::run(&cli.conn, duration.map(Duration::from_secs), quiet).await;
    }
    let (client, report) = open(&cli.conn).await?;
    if let Some(w) = &report.warning {
        eprintln!("warning: {w}");
    }
    let mut out = BufWriter::new(std::io::stdout().lock());
    match cli.command {
        Command::Version => {
            if cli.json {
                serde_json::to_writer_pretty(
                    &mut out,
                    &serde_json::json!({
                        "client_version": report.client_version,
                        "library_version": report.library_version,
                        "protocol": report.protocol,
                        "latency_ms": report.latency.as_secs_f64() * 1e3,
                        "torrents": report.torrents,
                        "endpoint": client.endpoint().to_string(),
                    }),
                )?;
                writeln!(out)?;
            } else {
                writeln!(
                    out,
                    "rtorrent {} (libtorrent {}) at {} over {:?}, {:.1} ms, {} torrents",
                    report.client_version,
                    report.library_version,
                    client.endpoint(),
                    report.protocol,
                    report.latency.as_secs_f64() * 1e3,
                    report.torrents
                )?;
            }
        }
        Command::List {
            view,
            sort,
            reverse,
            limit,
        } => list(&client, &mut out, &view, sort, reverse, limit, cli.json).await?,
        Command::Stats => stats(&client, &mut out, cli.json).await?,
        Command::Add {
            sources,
            dir,
            label,
            paused,
        } => add(&client, &mut out, sources, dir, label, paused).await?,
        Command::Call { method, args } => {
            let params = args
                .iter()
                .map(|a| match serde_json::from_str(a) {
                    Ok(j) => jsonrpc::from_json(j),
                    Err(_) => Value::String(a.clone()),
                })
                .collect();
            let result = client.call(&method, params).await?;
            let json = jsonrpc::to_json(&result).unwrap_or_else(|_| format!("{result:?}").into());
            writeln!(out, "{}", serde_json::to_string_pretty(&json)?)?;
        }
        Command::Bench { fields, repeat } => bench(&client, &mut out, fields, repeat).await?,
        Command::Profile(_) | Command::Watch { .. } => unreachable!(),
    }
    out.flush()?;
    Ok(())
}

rows! {
    /// What `list` shows.
    struct ListRow: DownloadField {
        hash: String = Hash,
        name: String = Name,
        size: i64 = SizeBytes,
        done: i64 = CompletedBytes,
        state: i64 = State,
        open: bool = IsOpen,
        active: bool = IsActive,
        complete: bool = Complete,
        hashing: i64 = Hashing,
        message: String = Message,
        down: i64 = DownRate,
        up: i64 = UpRate,
        ratio: i64 = Ratio,
        label: String = Custom1,
        added: i64 = LoadDate,
        finished: i64 = TimestampFinished,
        queued: String = Queued,
    }
}

impl ListRow {
    /// Core's status rules, without the live inputs only the engine has (stall timing,
    /// tracker health).
    fn status(&self) -> Status {
        let inputs = Inputs {
            started: self.state == 1,
            open: self.open,
            active: self.active,
            complete: self.complete || (!self.open && self.finished > 0),
            hashing: self.hashing != 0,
            message: status::classify_message(&self.message),
            queued: self.queued == "1",
            has_metadata: self.size > 0,
            ..Default::default()
        };
        status::derive(&inputs, status::STALL_AFTER_SECS)
    }

    fn progress(&self) -> f64 {
        if self.size > 0 {
            self.done as f64 / self.size as f64
        } else {
            0.0
        }
    }
}

async fn list(
    client: &Client,
    out: &mut impl Write,
    view: &str,
    sort: SortKey,
    reverse: bool,
    limit: Option<usize>,
    json: bool,
) -> Result<()> {
    let start = Instant::now();
    let mut rows: Vec<ListRow> = client.downloads(view).await?;
    let fetched = start.elapsed();
    match sort {
        SortKey::Name => rows.sort_by_cached_key(|r| r.name.to_lowercase()),
        SortKey::Size => rows.sort_by_key(|r| r.size),
        SortKey::Progress => rows.sort_by(|a, b| a.progress().total_cmp(&b.progress())),
        SortKey::Down => rows.sort_by_key(|r| r.down),
        SortKey::Up => rows.sort_by_key(|r| r.up),
        SortKey::Ratio => rows.sort_by_key(|r| r.ratio),
        SortKey::Added => rows.sort_by_key(|r| r.added),
        SortKey::Status => rows.sort_by_key(|r| r.status()),
    }
    if reverse {
        rows.reverse();
    }
    let total = rows.len();
    rows.truncate(limit.unwrap_or(usize::MAX));
    if json {
        for r in &rows {
            serde_json::to_writer(
                &mut *out,
                &serde_json::json!({
                    "hash": r.hash, "name": r.name, "size": r.size, "completed": r.done,
                    "progress": r.progress(), "status": r.status().label(), "down_rate": r.down,
                    "up_rate": r.up, "ratio": r.ratio as f64 / 1000.0, "label": r.label,
                    "message": r.message, "added": r.added,
                }),
            )?;
            writeln!(out)?;
        }
    } else {
        writeln!(
            out,
            "{:<11} {:>6} {:>10} {:>11} {:>11} {:>6}  {:<14} NAME",
            "STATUS", "DONE", "SIZE", "DOWN", "UP", "RATIO", "LABEL"
        )?;
        for r in &rows {
            writeln!(
                out,
                "{:<11} {:>5.1}% {:>10} {:>11} {:>11} {:>6.2}  {:<14} {}",
                r.status().label(),
                r.progress() * 100.0,
                bytes(r.size.max(0) as u64),
                rate(r.down.max(0) as u64),
                rate(r.up.max(0) as u64),
                r.ratio as f64 / 1000.0,
                truncate(&r.label, 14),
                r.name
            )?;
        }
        writeln!(
            out,
            "{} of {total} torrents in view {view:?} (fetched in {:.0} ms)",
            rows.len(),
            fetched.as_secs_f64() * 1e3
        )?;
    }
    Ok(())
}

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_owned()
    } else {
        s.chars().take(n - 1).chain(['…']).collect()
    }
}

async fn stats(client: &Client, out: &mut impl Write, json: bool) -> Result<()> {
    use rtorrent_rpc::cmd::{system, throttle};
    let calls = [
        throttle::global_down_rate(),
        throttle::global_up_rate(),
        throttle::global_down_max_rate(),
        throttle::global_up_max_rate(),
        throttle::global_down_total(),
        throttle::global_up_total(),
        system::listen_port(),
        system::dht_statistics(),
    ];
    let r = client.multicall(&calls).await?;
    let int = |i: usize| {
        r[i].as_ref()
            .ok()
            .and_then(Value::as_i64)
            .unwrap_or(0)
            .max(0) as u64
    };
    let dht_nodes = r[7]
        .as_ref()
        .ok()
        .and_then(|v| v.get("nodes"))
        .and_then(Value::as_i64);
    let rows: Vec<ListRow> = client.downloads("main").await?;
    let mut counts = std::collections::BTreeMap::new();
    for row in &rows {
        *counts.entry(row.status()).or_insert(0usize) += 1;
    }
    if json {
        let by_status: serde_json::Map<String, serde_json::Value> = counts
            .iter()
            .map(|(s, n)| (s.label().to_owned(), (*n).into()))
            .collect();
        serde_json::to_writer_pretty(
            &mut *out,
            &serde_json::json!({
                "down_rate": int(0), "up_rate": int(1), "down_limit": int(2), "up_limit": int(3),
                "down_total": int(4), "up_total": int(5), "listen_port": int(6), "dht_nodes": dht_nodes,
                "torrents": rows.len(), "by_status": by_status,
            }),
        )?;
        writeln!(out)?;
        return Ok(());
    }
    let limit = |v: u64| {
        if v == 0 {
            "no cap".to_owned()
        } else {
            format!("cap {}", rate(v))
        }
    };
    writeln!(
        out,
        "down  {:>11} ({})   session {}",
        rate(int(0)),
        limit(int(2)),
        bytes(int(4))
    )?;
    writeln!(
        out,
        "up    {:>11} ({})   session {}",
        rate(int(1)),
        limit(int(3)),
        bytes(int(5))
    )?;
    writeln!(
        out,
        "port  {}   DHT {}",
        int(6),
        dht_nodes.map_or("off".to_owned(), |n| format!("{n} nodes"))
    )?;
    writeln!(out, "{} torrents:", rows.len())?;
    for (s, n) in counts {
        writeln!(out, "  {:<12} {n}", s.label())?;
    }
    Ok(())
}

async fn add(
    client: &Client,
    out: &mut impl Write,
    sources: Vec<String>,
    dir: Option<String>,
    label: Option<String>,
    paused: bool,
) -> Result<()> {
    let mut options = Vec::new();
    if let Some(d) = dir {
        options.push(LoadOption::Directory(d));
    }
    if let Some(l) = label {
        options.push(LoadOption::Label(l));
    }
    let added_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs();
    options.push(LoadOption::Custom("addtime".into(), added_at.to_string()));
    let mut failed = 0;
    for src in &sources {
        let call = if src.starts_with("magnet:")
            || src.starts_with("http://")
            || src.starts_with("https://")
        {
            cmd::load::uri(src, !paused, &options)
        } else {
            let mut data = Vec::new();
            if src == "-" {
                std::io::stdin().read_to_end(&mut data)?;
            } else {
                data = std::fs::read(src).with_context(|| format!("reading {src}"))?;
            }
            if !data.starts_with(b"d") {
                eprintln!("{src}: not a .torrent file");
                failed += 1;
                continue;
            }
            cmd::load::raw(data, !paused, &options)
        };
        match client.run(&call).await {
            Ok(_) => writeln!(out, "added {src}")?,
            Err(e) => {
                eprintln!("{src}: {e}");
                failed += 1;
            }
        }
    }
    if failed > 0 {
        bail!("{failed} of {} sources failed", sources.len());
    }
    Ok(())
}

async fn bench(client: &Client, out: &mut impl Write, fields: usize, repeat: usize) -> Result<()> {
    let fields = &DownloadField::ALL[..fields.clamp(1, DownloadField::ALL.len())];
    let call = cmd::d::multicall2("main", fields);
    let mut times = Vec::new();
    let mut n = 0;
    for _ in 0..repeat.max(1) {
        let start = Instant::now();
        n = client
            .rows_into(&call, &mut rtorrent_rpc::rows::Table::default())
            .await?;
        times.push(start.elapsed());
    }
    times.sort();
    let ms = |d: Duration| d.as_secs_f64() * 1e3;
    writeln!(
        out,
        "d.multicall2 main × {} fields over {:?}: {n} rows; min {:.1} ms, median {:.1} ms, max {:.1} ms",
        fields.len(),
        client.protocol(),
        ms(times[0]),
        ms(times[times.len() / 2]),
        ms(*times.last().unwrap())
    )?;
    Ok(())
}

async fn profile_cmd(conn: &ConnArgs, cmd: ProfileCmd, json: bool) -> Result<()> {
    let path = config_path(conn);
    let mut cfg = Config::load(&path)?;
    match cmd {
        ProfileCmd::List => {
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "default": cfg.active_profile().map(|p| &p.name),
                        "profiles": cfg.profiles.iter().map(|p| serde_json::json!({"name": p.name, "url": p.url, "user": p.user})).collect::<Vec<_>>(),
                    }))?
                );
            } else if cfg.profiles.is_empty() {
                println!("no profiles in {}", path.display());
            } else {
                let default = cfg.active_profile().map(|p| p.name.clone());
                for p in &cfg.profiles {
                    let mark = if Some(&p.name) == default.as_ref() {
                        "*"
                    } else {
                        " "
                    };
                    println!(
                        "{mark} {:<16} {}{}",
                        p.name,
                        p.url,
                        p.user
                            .as_ref()
                            .map(|u| format!(" (user {u})"))
                            .unwrap_or_default()
                    );
                }
            }
        }
        ProfileCmd::Add {
            name,
            url,
            user,
            protocol,
            local,
            fingerprint,
            password_stdin,
            default,
        } => {
            let profile = Profile {
                user: user.clone(),
                protocol: preference(protocol),
                local_filesystem: local,
                tls_fingerprint: fingerprint,
                ..Profile::new(&name, &url)
            };
            profile.endpoint()?;
            if password_stdin {
                let mut pw = String::new();
                std::io::stdin().read_line(&mut pw)?;
                KeyringStore.set(&name, pw.trim_end_matches(['\r', '\n']))?;
            }
            cfg.upsert(profile);
            if default {
                cfg.default_profile = Some(name.clone());
            }
            cfg.save(&path)?;
            println!("saved profile {name:?} to {}", path.display());
        }
        ProfileCmd::Remove { name } => {
            let removed = cfg
                .remove(&name)
                .with_context(|| format!("no profile named {name:?}"))?;
            if removed.user.is_some() {
                KeyringStore.delete(&name)?;
            }
            cfg.save(&path)?;
            println!("removed profile {name:?}");
        }
        ProfileCmd::Test { name } => {
            let profile = match name.or(conn.profile.clone()) {
                Some(n) => cfg
                    .profile(&n)
                    .cloned()
                    .with_context(|| format!("no profile named {n:?}"))?,
                None => resolve_profile(conn)?,
            };
            let password = password_for(conn, &profile);
            match blackbird_core::test_connection(&profile, password.as_deref()).await {
                Ok(r) => {
                    println!(
                        "ok: rtorrent {} over {:?}, {:.1} ms, {} torrents",
                        r.client_version,
                        r.protocol,
                        r.latency.as_secs_f64() * 1e3,
                        r.torrents
                    );
                    if let Some(w) = r.warning {
                        println!("warning: {w}");
                    }
                }
                Err(e) => bail!("{}: {e}", profile.name),
            }
        }
        ProfileCmd::Detect => {
            let found = detect_sockets();
            if found.is_empty() {
                println!("no rtorrent sockets found");
            }
            for p in found {
                println!("unix://{}", p.display());
            }
        }
    }
    Ok(())
}
