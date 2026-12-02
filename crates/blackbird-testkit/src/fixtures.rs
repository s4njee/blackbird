//! Synthetic torrents for scale tests (plan E0.3).
//!
//! [`generate`] writes N small but valid `.torrent` files, the payload data that makes each
//! one land in its intended state, and a `manifest.json`. [`load`] pushes them into a real
//! rtorrent with `load.raw*`, so the daemon needs no access to the `.torrent` files — only
//! to the payload directory (bind-mounted into the container).
//!
//! Torrents with data on disk carry libtorrent fast-resume data (`libtorrent_resume`: the
//! bitfield plus each file's mtime), so rtorrent trusts the payload instead of queueing
//! thousands of hash checks, which it works through one at a time.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use rtorrent_rpc::cmd::{self, LoadOption};
use rtorrent_rpc::{Call, Client};
use serde::{Deserialize, Serialize};

use crate::bencode::{self, Bencode};
use crate::names;

/// The state a fixture torrent should end up in once loaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scenario {
    /// Full data on disk, started.
    Seeding,
    /// Part of the data on disk, started. No peers exist, so in practice it stalls.
    Downloading,
    /// Part of the data on disk, started then paused.
    Paused,
    /// Full data on disk, stopped.
    StoppedComplete,
    /// No data, stopped.
    Stopped,
    /// No data, stopped, marked queued for Blackbird's queue (`d.custom=rstorrent.queued`).
    Queued,
    /// Full data on disk but unreadable (mode 000), started: a storage error.
    Errored,
}

impl Scenario {
    fn pick(rng: &mut fastrand::Rng) -> Self {
        match rng.u8(..100) {
            0..=34 => Scenario::Seeding,
            35..=49 => Scenario::Downloading,
            50..=64 => Scenario::Paused,
            65..=79 => Scenario::StoppedComplete,
            80..=89 => Scenario::Stopped,
            90..=94 => Scenario::Queued,
            _ => Scenario::Errored,
        }
    }

    fn data(self) -> DataOnDisk {
        match self {
            Scenario::Seeding | Scenario::StoppedComplete | Scenario::Errored => DataOnDisk::Full,
            Scenario::Downloading | Scenario::Paused => DataOnDisk::Partial,
            _ => DataOnDisk::None,
        }
    }

    pub fn starts(self) -> bool {
        matches!(
            self,
            Scenario::Seeding | Scenario::Downloading | Scenario::Paused | Scenario::Errored
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DataOnDisk {
    None,
    Partial,
    Full,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    /// `.torrent` file, relative to the manifest.
    pub file: String,
    pub hash: String,
    pub name: String,
    pub category: String,
    /// Directory (relative to the data root) passed to `d.directory.set`.
    pub dir: String,
    pub scenario: Scenario,
    pub size: u64,
    pub files: usize,
    pub tracker: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    pub seed: u64,
    pub piece_length: u64,
    pub torrents: Vec<Entry>,
}

impl Manifest {
    pub fn read(path: &Path) -> Result<Self> {
        let text =
            fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        Ok(serde_json::from_str(&text)?)
    }
}

#[derive(Debug, Clone)]
pub struct GenConfig {
    pub count: usize,
    pub seed: u64,
    pub out: PathBuf,
    /// Pieces per torrent are drawn from 1..=max_pieces (16 KiB each).
    pub max_pieces: usize,
}

pub const PIECE_LENGTH: u64 = 16 * 1024;

/// Write `count` torrents plus payload data under `out/` (`torrents/`, `data/`, `manifest.json`).
pub fn generate(cfg: &GenConfig) -> Result<Manifest> {
    let torrents_dir = cfg.out.join("torrents");
    let data_dir = cfg.out.join("data");
    fs::create_dir_all(&torrents_dir)?;
    fs::create_dir_all(&data_dir)?;
    let mut rng = fastrand::Rng::with_seed(cfg.seed);
    let mut entries = Vec::with_capacity(cfg.count);

    for i in 0..cfg.count {
        let category = *rng.choice(names::CATEGORIES.iter()).unwrap();
        // Keep names filesystem-safe; they become file and directory names in the daemon.
        let name = names::name_for(&mut rng, category, i).replace(['/', '—'], "-");
        let scenario = Scenario::pick(&mut rng);
        let dir = if category.is_empty() {
            "misc".to_owned()
        } else {
            category.replace(' ', "_")
        };
        let tracker = names::TRACKERS[names::tracker_index(&mut rng)];

        let pieces = rng.usize(1..=cfg.max_pieces.max(1));
        let total = pieces as u64 * PIECE_LENGTH - rng.u64(0..PIECE_LENGTH / 2);
        let payload: Vec<u8> = {
            let mut r =
                fastrand::Rng::with_seed(cfg.seed ^ (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
            (0..total).map(|_| r.u8(..)).collect()
        };
        let piece_hashes: Vec<u8> = payload
            .chunks(PIECE_LENGTH as usize)
            .flat_map(|c| sha1_smol::Sha1::from(c).digest().bytes())
            .collect();

        // A quarter are multi-file: split the payload into 2–4 files.
        let split: Vec<(String, std::ops::Range<usize>)> = if rng.u8(..4) == 0 && total > 3 {
            let n = rng.usize(2..=4);
            let step = total as usize / n;
            (0..n)
                .map(|k| {
                    let end = if k + 1 == n {
                        total as usize
                    } else {
                        (k + 1) * step
                    };
                    (format!("part_{k:02}.bin"), k * step..end)
                })
                .collect()
        } else {
            Vec::new()
        };

        let mut info = vec![
            ("name", Bencode::str(&name)),
            ("piece length", Bencode::Int(PIECE_LENGTH as i64)),
            ("pieces", Bencode::Bytes(piece_hashes)),
        ];
        if split.is_empty() {
            info.push(("length", Bencode::Int(total as i64)));
        } else {
            info.push((
                "files",
                Bencode::List(
                    split
                        .iter()
                        .map(|(p, r)| {
                            Bencode::dict([
                                ("length", Bencode::Int((r.end - r.start) as i64)),
                                ("path", Bencode::List(vec![Bencode::str(p)])),
                            ])
                        })
                        .collect(),
                ),
            ));
        }
        let info = Bencode::Dict(
            info.into_iter()
                .map(|(k, v)| (k.as_bytes().to_vec(), v))
                .collect(),
        );

        // Payload first: fast-resume data needs the files' mtimes.
        let mode = scenario.data();
        let mut resume = None;
        if mode != DataOnDisk::None {
            // Partial: the first half of the pieces are right, the rest zeroed.
            let good_pieces = if mode == DataOnDisk::Full {
                pieces
            } else {
                pieces / 2
            };
            let good = (good_pieces * PIECE_LENGTH as usize).min(total as usize);
            let content: Vec<u8> = payload
                .iter()
                .enumerate()
                .map(|(k, &b)| if k < good { b } else { 0 })
                .collect();
            let base = data_dir.join(&dir);
            let written: Vec<(PathBuf, std::ops::Range<usize>)> = if split.is_empty() {
                vec![(base.join(&name), 0..total as usize)]
            } else {
                split
                    .iter()
                    .map(|(p, r)| (base.join(&name).join(p), r.clone()))
                    .collect()
            };
            let mut files = Vec::new();
            for (path, range) in &written {
                fs::create_dir_all(path.parent().unwrap())?;
                // A previous run may have left an unreadable (Errored) file here.
                let _ = fs::remove_file(path);
                fs::write(path, &content[range.clone()])?;
                let first = range.start / PIECE_LENGTH as usize;
                let last = range.end.saturating_sub(1) / PIECE_LENGTH as usize;
                let completed = (first..=last).filter(|&c| c < good_pieces).count();
                files.push(Bencode::dict([
                    ("completed", Bencode::Int(completed as i64)),
                    ("mtime", Bencode::Int(mtime(path)?)),
                    ("priority", Bencode::Int(1)),
                ]));
            }
            let bitfield = if good_pieces == pieces {
                Bencode::Int(pieces as i64)
            } else {
                let mut bits = vec![0u8; pieces.div_ceil(8)];
                (0..good_pieces).for_each(|c| bits[c / 8] |= 0x80 >> (c % 8));
                Bencode::Bytes(bits)
            };
            resume = Some(Bencode::dict([
                ("bitfield", bitfield),
                ("files", Bencode::List(files)),
            ]));
            if scenario == Scenario::Errored {
                for (path, _) in &written {
                    set_unreadable(path)?;
                }
            }
        }

        let mut doc = vec![
            // `.invalid` never resolves, so announces fail fast and stay local. It replaces the
            // real TLD so subdomain grouping still behaves realistically.
            (
                "announce",
                Bencode::str(&format!("http://{}/announce", invalid_host(tracker))),
            ),
            ("created by", Bencode::str("blackbird-testkit")),
            ("creation date", Bencode::Int(1_700_000_000 + i as i64)),
            ("info", info),
        ];
        if let Some(r) = resume {
            doc.push(("libtorrent_resume", r));
        }
        let doc = Bencode::Dict(
            doc.into_iter()
                .map(|(k, v)| (k.as_bytes().to_vec(), v))
                .collect(),
        );
        let bytes = doc.encode();
        let hash = bencode::info_hash_hex(&bytes).expect("we just encoded an info dict");
        let file = format!("torrents/{i:06}.torrent");
        fs::write(cfg.out.join(&file), &bytes)?;

        entries.push(Entry {
            file,
            hash,
            name,
            category: category.to_owned(),
            dir,
            scenario,
            size: total,
            files: split.len().max(1),
            tracker: tracker.to_owned(),
        });
    }

    let manifest = Manifest {
        seed: cfg.seed,
        piece_length: PIECE_LENGTH,
        torrents: entries,
    };
    fs::write(
        cfg.out.join("manifest.json"),
        serde_json::to_vec_pretty(&manifest)?,
    )?;
    Ok(manifest)
}

#[derive(Debug, Default, Clone, Copy)]
pub struct LoadReport {
    pub loaded: usize,
    pub failed: usize,
}

/// Load every manifest entry into the daemon. `data_root` is where the daemon sees `data/`.
/// `on_progress` is called after each batch with (done, total).
pub async fn load(
    client: &Client,
    manifest_path: &Path,
    data_root: &str,
    batch: usize,
    mut on_progress: impl FnMut(usize, usize),
) -> Result<LoadReport> {
    let manifest = Manifest::read(manifest_path)?;
    let base = manifest_path.parent().unwrap_or(Path::new("."));
    let total = manifest.torrents.len();
    let mut report = LoadReport::default();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs();

    for chunk in manifest.torrents.chunks(batch.max(1)) {
        let mut calls = Vec::with_capacity(chunk.len());
        for e in chunk {
            let bytes =
                fs::read(base.join(&e.file)).with_context(|| format!("reading {}", e.file))?;
            let dir = format!("{}/{}", data_root.trim_end_matches('/'), e.dir);
            let mut options = vec![
                LoadOption::Directory(dir),
                LoadOption::Label(e.category.clone()),
                LoadOption::Custom("addtime".into(), now.to_string()),
            ];
            if e.scenario == Scenario::Queued {
                options.push(LoadOption::Custom("rstorrent.queued".into(), "1".into()));
            }
            calls.push(cmd::load::raw(bytes, e.scenario.starts(), &options));
        }
        for r in client.multicall(&calls).await? {
            match r {
                Ok(_) => report.loaded += 1,
                Err(_) => report.failed += 1,
            }
        }
        on_progress(report.loaded + report.failed, total);
    }

    // Pause after starting, so the daemon has opened them first.
    let pauses: Vec<Call> = manifest
        .torrents
        .iter()
        .filter(|e| e.scenario == Scenario::Paused)
        .map(|e| cmd::d::pause(&e.hash))
        .collect();
    for chunk in pauses.chunks(batch.max(1)) {
        client.multicall(chunk).await?;
    }
    if report.loaded == 0 && total > 0 {
        bail!("no torrents were loaded");
    }
    Ok(report)
}

/// `bt1.archive.org` → `bt1.archive.invalid`.
fn invalid_host(host: &str) -> String {
    match host.rsplit_once('.') {
        Some((rest, _)) => format!("{rest}.invalid"),
        None => format!("{host}.invalid"),
    }
}

fn mtime(path: &Path) -> Result<i64> {
    let modified = fs::metadata(path)?.modified()?;
    Ok(modified.duration_since(std::time::UNIX_EPOCH)?.as_secs() as i64)
}

#[cfg(unix)]
fn set_unreadable(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    Ok(fs::set_permissions(
        path,
        fs::Permissions::from_mode(0o000),
    )?)
}

#[cfg(not(unix))]
fn set_unreadable(_: &Path) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_valid_torrents_and_data() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = GenConfig {
            count: 60,
            seed: 7,
            out: dir.path().into(),
            max_pieces: 3,
        };
        let m = generate(&cfg).unwrap();
        assert_eq!(m.torrents.len(), 60);
        let reread = Manifest::read(&dir.path().join("manifest.json")).unwrap();
        assert_eq!(reread.torrents.len(), 60);
        for e in &m.torrents {
            let bytes = fs::read(dir.path().join(&e.file)).unwrap();
            assert_eq!(bencode::info_hash_hex(&bytes).unwrap(), e.hash);
            let on_disk = dir.path().join("data").join(&e.dir).join(&e.name);
            assert_eq!(
                on_disk.exists(),
                e.scenario.data() != DataOnDisk::None,
                "{e:?}"
            );
        }
        // Every scenario shows up in a reasonably sized sample.
        let m = generate(&GenConfig { count: 400, ..cfg }).unwrap();
        for s in [
            Scenario::Seeding,
            Scenario::Downloading,
            Scenario::Paused,
            Scenario::StoppedComplete,
            Scenario::Stopped,
            Scenario::Queued,
            Scenario::Errored,
        ] {
            assert!(m.torrents.iter().any(|e| e.scenario == s), "missing {s:?}");
        }
    }
}
