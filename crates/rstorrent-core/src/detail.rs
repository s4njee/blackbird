//! The General tab's extra data and the maths behind its piece map and availability bar
//! (plan E7.2).

use crate::InfoHash;

/// What the General tab polls for the selected torrent, beyond the store's row.
#[derive(Debug, Clone, PartialEq)]
pub struct GeneralDetail {
    pub hash: InfoHash,
    /// `d.bitfield`: hex, MSB first; empty while the torrent is closed (F5).
    pub bitfield: String,
    /// `d.chunks_seen`: two hex digits per chunk.
    pub chunks_seen: String,
    pub size_chunks: u64,
    pub completed_chunks: u64,
    /// `d.skip.total`: bytes discarded (the closest thing to "wasted").
    pub wasted: u64,
    pub peers_max: u64,
    pub peers_connected: u64,
    /// `d.timestamp.started`, unix seconds (0 if never started).
    pub started_at: i64,
    /// The soonest tracker announce, unix seconds.
    pub next_announce: Option<i64>,
}

/// One piece-map cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cell {
    Missing,
    /// Some of its chunks are present: the percentage (1–99). rtorrent doesn't say which
    /// chunks are in progress, so this is the closest it gets to "partial".
    Partial(u8),
    Have,
}

/// Downsample a bitfield into `cells` cells: a cell is `Have` only when all of its chunks
/// are present. `None` when there's no bitfield to show.
pub fn piece_cells(bitfield_hex: &str, size_chunks: u64, cells: usize) -> Option<Vec<Cell>> {
    let n = size_chunks as usize;
    if n == 0 || cells == 0 || bitfield_hex.len() < n.div_ceil(8) * 2 {
        return None;
    }
    let bytes: Vec<u8> = (0..n.div_ceil(8))
        .map(|i| u8::from_str_radix(&bitfield_hex[i * 2..i * 2 + 2], 16))
        .collect::<Result<_, _>>()
        .ok()?;
    let have = |i: usize| bytes[i / 8] & (0x80 >> (i % 8)) != 0;
    Some(
        (0..cells)
            .map(|c| {
                let lo = c * n / cells;
                let hi = ((c + 1) * n / cells).max(lo + 1).min(n);
                let got = (lo..hi).filter(|&i| have(i)).count();
                match got {
                    0 => Cell::Missing,
                    g if g == hi - lo => Cell::Have,
                    g => Cell::Partial(((g * 100) / (hi - lo)).clamp(1, 99) as u8),
                }
            })
            .collect(),
    )
}

/// Distributed copies from `d.chunks_seen`: the rarest chunk's count plus the fraction of
/// chunks seen more often than that.
pub fn availability(chunks_seen_hex: &str) -> Option<f64> {
    if chunks_seen_hex.is_empty() || !chunks_seen_hex.len().is_multiple_of(2) {
        return None;
    }
    let counts: Vec<u8> = (0..chunks_seen_hex.len() / 2)
        .map(|i| u8::from_str_radix(&chunks_seen_hex[i * 2..i * 2 + 2], 16))
        .collect::<Result<_, _>>()
        .ok()?;
    let min = *counts.iter().min()?;
    let above = counts.iter().filter(|&&c| c > min).count();
    Some(min as f64 + above as f64 / counts.len() as f64)
}

/// The soonest positive time in a `t1|t2|…|` list.
pub fn next_announce(cat: &str) -> Option<i64> {
    cat.split('|')
        .filter_map(|t| t.parse::<i64>().ok())
        .filter(|&t| t > 0)
        .min()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_downsample_and_mark_partials() {
        // 16 chunks: first 8 present, then alternating.
        let cells = piece_cells("FFAA", 16, 4).unwrap();
        assert_eq!(
            cells,
            vec![Cell::Have, Cell::Have, Cell::Partial(50), Cell::Partial(50)]
        );
        // Fewer chunks than cells: each cell maps to one chunk.
        let cells = piece_cells("80", 2, 4).unwrap();
        assert_eq!(
            cells,
            vec![Cell::Have, Cell::Have, Cell::Missing, Cell::Missing]
        );
        assert_eq!(
            piece_cells("", 16, 4),
            None,
            "closed torrents have no bitfield"
        );
        assert_eq!(piece_cells("ZZZZ", 16, 4), None);
    }

    #[test]
    fn distributed_copies() {
        assert_eq!(availability("020203"), Some(2.0 + 1.0 / 3.0));
        assert_eq!(availability("000000"), Some(0.0));
        assert_eq!(availability(""), None);
        assert_eq!(next_announce("0|1700000500|1700000100|"), Some(1700000100));
        assert_eq!(next_announce(""), None);
    }
}
