//! `blackbird-testkit`: fixtures, mock daemon and M0 spike measurements.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::Result;
use blackbird_testkit::fixtures::{self, GenConfig};
use blackbird_testkit::mock::{MockConfig, MockServer};
use blackbird_testkit::spikes;
use clap::{Parser, Subcommand};
use rtorrent_rpc::{Client, Endpoint};

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Generate synthetic .torrent files, payload data and a manifest.
    Gen {
        #[arg(long, default_value_t = 1000)]
        count: usize,
        #[arg(long, default_value = "fixtures")]
        out: PathBuf,
        #[arg(long, default_value_t = 1)]
        seed: u64,
        /// Pieces per torrent are 1..=N (16 KiB each).
        #[arg(long, default_value_t = 2)]
        max_pieces: usize,
    },
    /// Bulk-load a generated set into rtorrent.
    Load {
        #[arg(long, env = "BLACKBIRD_URL")]
        url: Endpoint,
        #[arg(long, default_value = "fixtures/manifest.json")]
        manifest: PathBuf,
        /// Where the daemon sees the fixture's `data/` directory.
        #[arg(long, default_value = "/downloads/fixtures/data")]
        data_root: String,
        #[arg(long, default_value_t = 100)]
        batch: usize,
    },
    /// Run the mock daemon until interrupted.
    Mock {
        #[arg(long, default_value_t = 10_000)]
        torrents: usize,
        #[arg(long, default_value = "127.0.0.1:5000")]
        tcp: std::net::SocketAddr,
        #[arg(long)]
        unix: Option<PathBuf>,
        #[arg(long, default_value_t = 0)]
        latency_ms: u64,
        #[arg(long, default_value_t = 0.0)]
        fault_rate: f64,
        /// Freeze the clock at this Unix time and keep rates fixed, for screenshots.
        #[arg(long)]
        frozen: Option<i64>,
    },
    /// S1: audit rtorrent's method surface against the plan's field mapping.
    Audit {
        #[arg(long, env = "BLACKBIRD_URL")]
        url: Endpoint,
    },
    /// S2: cost of finding active torrents via views.
    Views {
        #[arg(long, env = "BLACKBIRD_URL")]
        url: Endpoint,
        #[arg(long, default_value_t = 5)]
        repeats: usize,
    },
    /// Record real responses as rtorrent-rpc test fixtures.
    Record {
        #[arg(long, env = "BLACKBIRD_URL")]
        url: Endpoint,
        #[arg(long, default_value = "crates/rtorrent-rpc/tests/fixtures")]
        out: PathBuf,
    },
    /// S3: d.multicall2 cost by field count and protocol.
    Bench {
        #[arg(long, env = "BLACKBIRD_URL")]
        url: Endpoint,
        #[arg(long, default_value_t = 5)]
        repeats: usize,
    },
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Gen {
            count,
            out,
            seed,
            max_pieces,
        } => {
            let start = Instant::now();
            let m = fixtures::generate(&GenConfig {
                count,
                seed,
                out: out.clone(),
                max_pieces,
            })?;
            eprintln!(
                "generated {} torrents in {} ({:.1?})",
                m.torrents.len(),
                out.display(),
                start.elapsed()
            );
        }
        Command::Load {
            url,
            manifest,
            data_root,
            batch,
        } => smol::block_on(async {
            let client = Client::new(url).with_timeout(Duration::from_secs(120));
            let start = Instant::now();
            let r = fixtures::load(&client, &manifest, &data_root, batch, |done, total| {
                eprint!("\rloaded {done}/{total}");
            })
            .await?;
            eprintln!(
                "\rloaded {} torrents ({} failed) in {:.1?}",
                r.loaded,
                r.failed,
                start.elapsed()
            );
            anyhow::Ok(())
        })?,
        Command::Mock {
            torrents,
            tcp,
            unix,
            latency_ms,
            fault_rate,
            frozen,
        } => {
            let mock = MockServer::start(MockConfig {
                torrents,
                frozen_at: frozen,
                tcp: Some(tcp),
                unix,
                latency: Duration::from_millis(latency_ms),
                fault_rate,
                ..Default::default()
            })?;
            eprintln!(
                "mock rtorrent with {torrents} torrents on {}",
                mock.endpoint()
            );
            if let Some(u) = mock.unix_endpoint() {
                eprintln!("also on {u}");
            }
            loop {
                std::thread::park();
            }
        }
        Command::Audit { url } => println!("{}", smol::block_on(spikes::audit(&Client::new(url)))?),
        Command::Views { url, repeats } => println!(
            "{}",
            smol::block_on(spikes::views(&Client::new(url), repeats))?
        ),
        Command::Record { url, out } => {
            let files = smol::block_on(blackbird_testkit::record::record(&Client::new(url), &out))?;
            eprintln!("wrote {} fixtures to {}", files.len(), out.display());
        }
        Command::Bench { url, repeats } => println!(
            "{}",
            smol::block_on(spikes::bench(&Client::new(url), repeats))?
        ),
    }
    Ok(())
}
