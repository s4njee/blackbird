//! 5-minute speed history for the global rates and every recently active torrent (E2.5).

use std::collections::HashMap;

use crate::InfoHash;

/// Samples kept per series: 300 × 1 s = 5 minutes.
pub const SAMPLES: usize = 300;

/// A fixed ring of (down, up) samples, oldest first when read.
#[derive(Debug, Clone)]
pub struct Series {
    down: Box<[u32; SAMPLES]>,
    up: Box<[u32; SAMPLES]>,
    head: usize,
    len: usize,
    /// Samples since the last non-zero rate; the series is dropped after a full window.
    idle: usize,
}

impl Default for Series {
    fn default() -> Self {
        Series {
            down: Box::new([0; SAMPLES]),
            up: Box::new([0; SAMPLES]),
            head: 0,
            len: 0,
            idle: 0,
        }
    }
}

impl Series {
    /// Record one sample (bytes/s, saturating at 4 GiB/s).
    pub fn push(&mut self, down: u64, up: u64) {
        self.down[self.head] = down.min(u32::MAX as u64) as u32;
        self.up[self.head] = up.min(u32::MAX as u64) as u32;
        self.head = (self.head + 1) % SAMPLES;
        self.len = (self.len + 1).min(SAMPLES);
        self.idle = if down == 0 && up == 0 {
            self.idle + 1
        } else {
            0
        };
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// (down, up) samples, oldest first.
    pub fn samples(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        let start = (self.head + SAMPLES - self.len) % SAMPLES;
        (0..self.len).map(move |k| {
            let i = (start + k) % SAMPLES;
            (self.down[i], self.up[i])
        })
    }

    pub fn peak(&self) -> u32 {
        self.samples().map(|(d, u)| d.max(u)).max().unwrap_or(0)
    }

    pub fn average(&self) -> (u64, u64) {
        if self.len == 0 {
            return (0, 0);
        }
        let (d, u) = self
            .samples()
            .fold((0u64, 0u64), |(a, b), (d, u)| (a + d as u64, b + u as u64));
        (d / self.len as u64, u / self.len as u64)
    }
}

/// Global and per-torrent series.
#[derive(Debug, Default)]
pub struct History {
    pub global: Series,
    torrents: HashMap<InfoHash, Series>,
}

impl History {
    /// Record one second: global totals and each torrent's rates. Torrents not listed got a
    /// zero sample; series idle for a full window are released.
    pub fn record(
        &mut self,
        global: (u64, u64),
        active: impl IntoIterator<Item = (InfoHash, u64, u64)>,
    ) {
        self.global.push(global.0, global.1);
        let mut seen = std::collections::HashSet::new();
        for (hash, d, u) in active {
            if d == 0 && u == 0 && !self.torrents.contains_key(&hash) {
                continue;
            }
            self.torrents.entry(hash).or_default().push(d, u);
            seen.insert(hash);
        }
        for (hash, s) in self.torrents.iter_mut() {
            if !seen.contains(hash) {
                s.push(0, 0);
            }
        }
        self.torrents.retain(|_, s| s.idle < SAMPLES);
    }

    pub fn torrent(&self, hash: &InfoHash) -> Option<&Series> {
        self.torrents.get(hash)
    }

    pub fn tracked(&self) -> usize {
        self.torrents.len()
    }

    /// Approximate heap use, for the E2.5 memory budget.
    pub fn memory_bytes(&self) -> usize {
        (self.torrents.len() + 1) * (2 * SAMPLES * 4 + std::mem::size_of::<Series>() + 48)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_order_and_stats() {
        let mut s = Series::default();
        for i in 0..(SAMPLES as u64 + 5) {
            s.push(i, 1);
        }
        let v: Vec<_> = s.samples().map(|(d, _)| d).collect();
        assert_eq!(v.len(), SAMPLES);
        assert_eq!((v[0], *v.last().unwrap()), (5, SAMPLES as u32 + 4));
        assert_eq!(s.peak(), SAMPLES as u32 + 4);
        assert_eq!(s.average().1, 1);
    }

    #[test]
    fn idle_series_are_released() {
        let mut h = History::default();
        let a = InfoHash([1; 20]);
        h.record((5, 5), [(a, 5, 0)]);
        assert_eq!(h.tracked(), 1);
        for _ in 0..SAMPLES {
            h.record((0, 0), []);
        }
        assert_eq!(h.tracked(), 0);
        // Idle torrents never get a series.
        h.record((0, 0), [(a, 0, 0)]);
        assert_eq!(h.tracked(), 0);
    }

    #[test]
    fn memory_budget() {
        // E2.5: 10k torrents with 500 active stays under 10 MB.
        let mut h = History::default();
        let active: Vec<_> = (0..500u32)
            .map(|i| {
                (
                    InfoHash([(i % 251) as u8; 20].map(|b| b ^ (i / 251) as u8)),
                    1000,
                    10,
                )
            })
            .collect();
        for _ in 0..SAMPLES {
            h.record((1, 1), active.iter().copied());
        }
        assert!(h.memory_bytes() < 10 << 20, "{} bytes", h.memory_bytes());
    }
}
