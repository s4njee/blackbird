//! The multicall row shapes the poller requests (plan §3.3, ADR-0003).

use rtorrent_rpc::cmd::{DownloadField, FileField, PeerField, TrackerField};
use rtorrent_rpc::rows;

rows! {
    /// Tiers T0–T2: what changes from second to second.
    pub struct SlimRow: DownloadField {
        pub hash: String = Hash,
        pub state: i64 = State,
        pub open: bool = IsOpen,
        pub active: bool = IsActive,
        pub complete: bool = Complete,
        pub hashing: i64 = Hashing,
        pub down_rate: u64 = DownRate,
        pub up_rate: u64 = UpRate,
        pub completed_bytes: u64 = CompletedBytes,
        pub message: String = Message,
        pub peers: i64 = PeersAccounted,
        pub seeds: i64 = PeersComplete,
        pub up_total: u64 = UpTotal,
        pub queued: String = Queued,
        pub paused_by_us: String = PausedByRstorrent,
        pub forced: String = Forced,
    }
}

rows! {
    /// Tier T3: fetched for new torrents and refreshed slowly.
    pub struct StaticRow: DownloadField {
        pub hash: String = Hash,
        pub name: String = Name,
        pub size_bytes: u64 = SizeBytes,
        pub chunk_size: u64 = ChunkSize,
        pub size_chunks: u64 = SizeChunks,
        pub category: String = Custom1,
        pub directory: String = Directory,
        pub load_date: i64 = LoadDate,
        pub creation_date: i64 = CreationDate,
        pub add_time: String = AddTime,
        pub multi_file: bool = IsMultiFile,
        pub files: u64 = SizeFiles,
        pub private: bool = IsPrivate,
        pub started_at: i64 = TimestampStarted,
        pub finished_at: i64 = TimestampFinished,
        pub priority: i64 = Priority,
        pub queue_position: String = QueuePosition,
        /// `d.throttle_name`: Blackbird's per-torrent limit groups are `rst_<down>_<up>` (KiB/s).
        pub throttle: String = ThrottleName,
        pub tracker_urls: String = TrackerUrls,
    }
}

rows! {
    /// Tier T4: swarm sizes and tracker health for every torrent (spike F10).
    pub struct SwarmRow: DownloadField {
        pub hash: String = Hash,
        pub scrape: String = TrackerScrape,
    }
}

rows! {
    /// The Peers tab (design: address, conn, client, flags, progress, rates, downloaded).
    pub struct PeerRow: PeerField {
        pub id: String = Id,
        pub address: String = Address,
        pub port: i64 = Port,
        pub client: String = ClientVersion,
        pub progress_percent: i64 = CompletedPercent,
        pub down_rate: u64 = DownRate,
        pub up_rate: u64 = UpRate,
        pub down_total: u64 = DownTotal,
        pub encrypted: bool = IsEncrypted,
        pub incoming: bool = IsIncoming,
        pub snubbed: bool = IsSnubbed,
        pub up_total: u64 = UpTotal,
        pub obfuscated: bool = IsObfuscated,
        pub preferred: bool = IsPreferred,
        pub unwanted: bool = IsUnwanted,
        pub peer_rate: u64 = PeerRate,
    }
}

rows! {
    /// The Files tab.
    pub struct FileRow: FileField {
        pub path: String = Path,
        pub size_bytes: u64 = SizeBytes,
        pub size_chunks: u64 = SizeChunks,
        pub completed_chunks: u64 = CompletedChunks,
        pub priority: i64 = Priority,
    }
}

rows! {
    /// The Trackers tab.
    pub struct TrackerRow: TrackerField {
        pub url: String = Url,
        pub group: i64 = Group,
        pub enabled: bool = IsEnabled,
        pub busy: bool = IsBusy,
        pub seeders: i64 = ScrapeComplete,
        pub leechers: i64 = ScrapeIncomplete,
        pub next_announce: i64 = ActivityTimeNext,
        pub last_announce: i64 = ActivityTimeLast,
        pub failures: i64 = FailedCounter,
        pub successes: i64 = SuccessCounter,
    }
}

/// One tracker's entry in [`SwarmRow::scrape`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scrape {
    pub enabled: bool,
    pub seeders: u32,
    pub leechers: u32,
    pub failures: u32,
}

/// Parse `enabled:seeders:leechers:failures|…`; malformed entries are skipped.
pub fn parse_scrape(s: &str) -> Vec<Scrape> {
    s.split_terminator('|')
        .filter_map(|e| {
            let mut it = e.split(':').map(|n| n.trim().parse::<i64>().ok());
            let (en, se, le, fa) = (it.next()??, it.next()??, it.next()??, it.next()??);
            let u = |v: i64| v.clamp(0, u32::MAX as i64) as u32;
            Some(Scrape {
                enabled: en != 0,
                seeders: u(se),
                leechers: u(le),
                failures: u(fa),
            })
        })
        .collect()
}

/// The host of a tracker URL (`https://Tracker.Example:443/announce` → `tracker.example`).
pub fn tracker_host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let authority = rest.split(['/', '?']).next().unwrap_or(rest);
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    if let Some(v6) = host.strip_prefix('[') {
        return v6.split(']').next().unwrap_or(v6);
    }
    host.split(':').next().unwrap_or(host)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rtorrent_rpc::cmd::FromRow;

    #[test]
    fn row_kinds_match_fields() {
        SlimRow::check().unwrap();
        StaticRow::check().unwrap();
        SwarmRow::check().unwrap();
        PeerRow::check().unwrap();
        FileRow::check().unwrap();
        TrackerRow::check().unwrap();
    }

    #[test]
    fn scrape_parsing() {
        assert_eq!(
            parse_scrape("1:12:3:0|0:0:0:5|bad|"),
            vec![
                Scrape {
                    enabled: true,
                    seeders: 12,
                    leechers: 3,
                    failures: 0
                },
                Scrape {
                    enabled: false,
                    seeders: 0,
                    leechers: 0,
                    failures: 5
                },
            ]
        );
        assert!(parse_scrape("").is_empty());
    }

    #[test]
    fn hosts() {
        assert_eq!(
            tracker_host("https://tracker.example:443/announce?k=1"),
            "tracker.example"
        );
        assert_eq!(
            tracker_host("udp://open.tracker.org:1337/announce"),
            "open.tracker.org"
        );
        assert_eq!(tracker_host("http://user@h/announce"), "h");
        assert_eq!(tracker_host("http://[2001:db8::1]:80/a"), "2001:db8::1");
        assert_eq!(tracker_host("dht://"), "");
    }
}
