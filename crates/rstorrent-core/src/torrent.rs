//! `.torrent` and magnet parsing for the Add dialog (plan E6.1, E6.2), plus fast-resume
//! data so torrents whose files already exist skip rtorrent's hash check.

use std::path::Path;

use crate::InfoHash;
use crate::bencode::{self, Bencode};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TorrentFile {
    /// Path inside the torrent, `/`-separated (for single-file torrents: the name).
    pub path: String,
    pub length: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TorrentInfo {
    pub hash: InfoHash,
    pub name: String,
    pub piece_length: u64,
    pub pieces: usize,
    pub files: Vec<TorrentFile>,
    pub multi_file: bool,
    pub total: u64,
    pub trackers: Vec<String>,
    pub private: bool,
    pub comment: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TorrentError {
    #[error("not a .torrent file (bencode didn't parse)")]
    NotBencode,
    #[error("the torrent has no info dictionary")]
    NoInfo,
    #[error("the torrent is missing {0}")]
    Missing(&'static str),
    #[error("not a magnet link with a BitTorrent v1 hash")]
    BadMagnet,
}

fn text(b: &Bencode) -> Option<String> {
    b.as_bytes()
        .map(|x| String::from_utf8_lossy(x).into_owned())
}

impl TorrentInfo {
    pub fn parse(bytes: &[u8]) -> Result<Self, TorrentError> {
        let doc = bencode::decode(bytes).ok_or(TorrentError::NotBencode)?;
        let info = doc.get("info").ok_or(TorrentError::NoInfo)?;
        let hash: InfoHash = bencode::info_hash_hex(bytes)
            .ok_or(TorrentError::NoInfo)?
            .parse()
            .map_err(|_| TorrentError::NoInfo)?;
        let name = info
            .get("name")
            .and_then(text)
            .ok_or(TorrentError::Missing("a name"))?;
        let piece_length = info
            .get("piece length")
            .and_then(Bencode::as_int)
            .ok_or(TorrentError::Missing("a piece length"))?
            .max(0) as u64;
        let pieces = info
            .get("pieces")
            .and_then(Bencode::as_bytes)
            .map(|p| p.len() / 20)
            .ok_or(TorrentError::Missing("piece hashes"))?;
        let (files, multi_file) = match info.get("files").and_then(Bencode::as_list) {
            Some(list) => {
                let files = list
                    .iter()
                    .filter_map(|f| {
                        let length = f.get("length")?.as_int()?.max(0) as u64;
                        let parts: Vec<String> =
                            f.get("path")?.as_list()?.iter().filter_map(text).collect();
                        Some(TorrentFile {
                            path: parts.join("/"),
                            length,
                        })
                    })
                    .collect();
                (files, true)
            }
            None => {
                let length = info
                    .get("length")
                    .and_then(Bencode::as_int)
                    .ok_or(TorrentError::Missing("a length"))?
                    .max(0) as u64;
                (
                    vec![TorrentFile {
                        path: name.clone(),
                        length,
                    }],
                    false,
                )
            }
        };
        let mut trackers: Vec<String> = doc.get("announce").and_then(text).into_iter().collect();
        if let Some(tiers) = doc.get("announce-list").and_then(Bencode::as_list) {
            for url in tiers
                .iter()
                .filter_map(Bencode::as_list)
                .flatten()
                .filter_map(text)
            {
                if !trackers.contains(&url) {
                    trackers.push(url);
                }
            }
        }
        Ok(TorrentInfo {
            hash,
            total: files.iter().map(|f| f.length).sum(),
            name,
            piece_length,
            pieces,
            files,
            multi_file,
            trackers,
            private: info.get("private").and_then(Bencode::as_int) == Some(1),
            comment: doc.get("comment").and_then(text),
        })
    }

    /// Where each file would live under `save_dir` (rtorrent appends the name for multi-file
    /// torrents when using `d.directory.set`).
    pub fn file_paths(&self, save_dir: &Path) -> Vec<std::path::PathBuf> {
        let root = if self.multi_file {
            save_dir.join(&self.name)
        } else {
            save_dir.to_path_buf()
        };
        self.files
            .iter()
            .map(|f| {
                if self.multi_file {
                    root.join(&f.path)
                } else {
                    root.join(&self.name)
                }
            })
            .collect()
    }
}

/// When every file already exists under `save_dir` with the right size, return the torrent
/// with libtorrent fast-resume data (all pieces present, file mtimes) so rtorrent skips the
/// hash check (E6.1 "Skip hash check"). Only meaningful when `save_dir` is on this machine.
pub fn with_fast_resume(bytes: &[u8], info: &TorrentInfo, save_dir: &Path) -> Option<Vec<u8>> {
    let mut entries = Vec::new();
    for (file, path) in info.files.iter().zip(info.file_paths(save_dir)) {
        let meta = std::fs::metadata(&path).ok()?;
        if meta.len() != file.length {
            return None;
        }
        let mtime = meta
            .modified()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_secs() as i64;
        let chunks = file.length.div_ceil(info.piece_length.max(1)) as i64;
        entries.push(Bencode::dict([
            ("completed", Bencode::Int(chunks)),
            ("mtime", Bencode::Int(mtime)),
            ("priority", Bencode::Int(1)),
        ]));
    }
    let Bencode::Dict(mut doc) = bencode::decode(bytes)? else {
        return None;
    };
    doc.insert(
        b"libtorrent_resume".to_vec(),
        Bencode::dict([
            ("bitfield", Bencode::Int(info.pieces as i64)),
            ("files", Bencode::List(entries)),
        ]),
    );
    Some(Bencode::Dict(doc).encode())
}

/// A parsed magnet link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Magnet {
    pub hash: InfoHash,
    pub name: Option<String>,
    pub trackers: Vec<String>,
}

impl Magnet {
    pub fn parse(uri: &str) -> Result<Self, TorrentError> {
        let query = uri
            .trim()
            .strip_prefix("magnet:?")
            .ok_or(TorrentError::BadMagnet)?;
        let mut hash = None;
        let mut name = None;
        let mut trackers = Vec::new();
        for pair in query.split('&') {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            let v = percent_decode(v);
            match k {
                "xt" => {
                    if let Some(h) = v.strip_prefix("urn:btih:") {
                        hash = match h.len() {
                            40 => h.parse().ok(),
                            32 => base32_hash(h),
                            _ => None,
                        };
                    }
                }
                "dn" => name = Some(v),
                "tr" => trackers.push(v),
                _ => {}
            }
        }
        Ok(Magnet {
            hash: hash.ok_or(TorrentError::BadMagnet)?,
            name,
            trackers,
        })
    }
}

pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                    out.push(v);
                    i += 3;
                    continue;
                }
                out.push(b'%');
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn base32_hash(s: &str) -> Option<InfoHash> {
    let mut bits = 0u64;
    let mut n = 0;
    let mut out = Vec::with_capacity(20);
    for c in s.bytes() {
        let v = match c.to_ascii_uppercase() {
            u @ b'A'..=b'Z' => u - b'A',
            d @ b'2'..=b'7' => d - b'2' + 26,
            _ => return None,
        };
        bits = (bits << 5) | v as u64;
        n += 5;
        if n >= 8 {
            n -= 8;
            out.push((bits >> n) as u8);
        }
    }
    out.try_into().ok().map(InfoHash)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(multi: bool) -> Vec<u8> {
        let mut info = vec![
            ("name", Bencode::str("demo")),
            ("piece length", Bencode::Int(16384)),
            ("pieces", Bencode::Bytes(vec![0; 40])),
            ("private", Bencode::Int(1)),
        ];
        if multi {
            info.push((
                "files",
                Bencode::List(vec![
                    Bencode::dict([
                        ("length", Bencode::Int(10)),
                        (
                            "path",
                            Bencode::List(vec![Bencode::str("a"), Bencode::str("b.txt")]),
                        ),
                    ]),
                    Bencode::dict([
                        ("length", Bencode::Int(20000)),
                        ("path", Bencode::List(vec![Bencode::str("c.bin")])),
                    ]),
                ]),
            ));
        } else {
            info.push(("length", Bencode::Int(20010)));
        }
        let info = Bencode::Dict(
            info.into_iter()
                .map(|(k, v)| (k.as_bytes().to_vec(), v))
                .collect(),
        );
        Bencode::dict([
            ("announce", Bencode::str("http://t1/announce")),
            (
                "announce-list",
                Bencode::List(vec![Bencode::List(vec![
                    Bencode::str("http://t1/announce"),
                    Bencode::str("udp://t2:1337"),
                ])]),
            ),
            ("comment", Bencode::str("hi")),
            ("info", info),
        ])
        .encode()
    }

    #[test]
    fn parses_single_and_multi_file() {
        let s = TorrentInfo::parse(&sample(false)).unwrap();
        assert_eq!(
            (s.name.as_str(), s.total, s.pieces, s.multi_file, s.private),
            ("demo", 20010, 2, false, true)
        );
        assert_eq!(s.trackers, vec!["http://t1/announce", "udp://t2:1337"]);
        assert_eq!(s.comment.as_deref(), Some("hi"));
        let m = TorrentInfo::parse(&sample(true)).unwrap();
        assert_eq!(
            m.files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(),
            vec!["a/b.txt", "c.bin"]
        );
        assert_ne!(m.hash, s.hash);
        assert_eq!(TorrentInfo::parse(b"nope"), Err(TorrentError::NotBencode));
        assert_eq!(
            TorrentInfo::parse(&Bencode::dict([("x", Bencode::Int(1))]).encode()),
            Err(TorrentError::NoInfo)
        );
    }

    #[test]
    fn fast_resume_only_when_files_match() {
        let dir = tempfile::tempdir().unwrap();
        let bytes = sample(true);
        let info = TorrentInfo::parse(&bytes).unwrap();
        assert!(
            with_fast_resume(&bytes, &info, dir.path()).is_none(),
            "no files yet"
        );
        std::fs::create_dir_all(dir.path().join("demo/a")).unwrap();
        std::fs::write(dir.path().join("demo/a/b.txt"), vec![0; 10]).unwrap();
        std::fs::write(dir.path().join("demo/c.bin"), vec![0; 19999]).unwrap();
        assert!(
            with_fast_resume(&bytes, &info, dir.path()).is_none(),
            "wrong size"
        );
        std::fs::write(dir.path().join("demo/c.bin"), vec![0; 20000]).unwrap();
        let resumed = with_fast_resume(&bytes, &info, dir.path()).unwrap();
        let doc = bencode::decode(&resumed).unwrap();
        assert_eq!(
            doc.get("libtorrent_resume")
                .and_then(|r| r.get("bitfield"))
                .and_then(Bencode::as_int),
            Some(2)
        );
        // The info hash is unchanged.
        assert_eq!(TorrentInfo::parse(&resumed).unwrap().hash, info.hash);
    }

    #[test]
    fn magnets() {
        let m = Magnet::parse("magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=Ubuntu+26.04%20desktop&tr=udp%3A%2F%2Ft%3A1337").unwrap();
        assert_eq!(
            m.hash.to_string(),
            "0123456789ABCDEF0123456789ABCDEF01234567"
        );
        assert_eq!(m.name.as_deref(), Some("Ubuntu 26.04 desktop"));
        assert_eq!(m.trackers, vec!["udp://t:1337"]);
        let b32 = Magnet::parse("magnet:?xt=urn:btih:AERUKZ4JVPG66AJDIVTYTK6N54ASGRLH").unwrap();
        assert_eq!(
            b32.hash.to_string(),
            "0123456789ABCDEF0123456789ABCDEF01234567"
        );
        assert!(Magnet::parse("https://example.com").is_err());
        assert!(Magnet::parse("magnet:?dn=x").is_err());
    }
}
