//! Decode responses recorded from rtorrent 0.15.7 (`blackbird-testkit record`) through the
//! typed layer. The recordings request every field of each field enum, so these tests
//! verify every declared field kind against the real daemon (plan E1.5).

use rtorrent_rpc::cmd::{DownloadField, FileField, FromRow, PeerField, RowsInto, TrackerField};
use rtorrent_rpc::{Error, Protocol, Value, jsonrpc, rows, xmlrpc};

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

const BOTH: [(Protocol, &str); 2] = [(Protocol::Xml, "xml"), (Protocol::Json, "json")];

rtorrent_rpc::rows! {
    /// Every download field, in `DownloadField::ALL` order.
    struct AllDownload: DownloadField {
        hash: String = Hash, name: String = Name, size_bytes: i64 = SizeBytes,
        completed_bytes: i64 = CompletedBytes, left_bytes: i64 = LeftBytes, down_rate: i64 = DownRate,
        up_rate: i64 = UpRate, down_total: i64 = DownTotal, up_total: i64 = UpTotal, ratio: i64 = Ratio,
        state: i64 = State, is_open: bool = IsOpen, is_active: bool = IsActive, complete: bool = Complete,
        is_hash_checking: bool = IsHashChecking, hashing: i64 = Hashing, message: String = Message,
        peers_complete: i64 = PeersComplete, peers_accounted: i64 = PeersAccounted,
        peers_connected: i64 = PeersConnected, peers_not_connected: i64 = PeersNotConnected,
        custom1: String = Custom1, load_date: i64 = LoadDate, creation_date: i64 = CreationDate,
        directory: String = Directory, directory_base: String = DirectoryBase, base_path: String = BasePath,
        chunk_size: i64 = ChunkSize, size_chunks: i64 = SizeChunks, completed_chunks: i64 = CompletedChunks,
        bitfield: String = Bitfield, chunks_seen: String = ChunksSeen, priority: i64 = Priority,
        throttle_name: String = ThrottleName, timestamp_started: i64 = TimestampStarted,
        timestamp_finished: i64 = TimestampFinished, tracker_size: i64 = TrackerSize,
        size_files: i64 = SizeFiles, is_multi_file: bool = IsMultiFile, is_private: bool = IsPrivate,
        free_diskspace: i64 = FreeDiskspace, skip_total: i64 = SkipTotal, peers_max: i64 = PeersMax,
        tracker_next_announce: String = TrackerNextAnnounce,
        add_time: String = AddTime, queue_position: String = QueuePosition, queued: String = Queued,
        paused_by_rstorrent: String = PausedByRstorrent, forced: String = Forced, tracker_urls: String = TrackerUrls,
        tracker_scrape: String = TrackerScrape,
        tags: String = Tags,
        limits: String = Limits,
    }
}

rtorrent_rpc::rows! {
    struct AllTracker: TrackerField {
        url: String = Url, group: i64 = Group, is_enabled: bool = IsEnabled, is_busy: bool = IsBusy,
        scrape_complete: i64 = ScrapeComplete, scrape_incomplete: i64 = ScrapeIncomplete,
        scrape_downloaded: i64 = ScrapeDownloaded, activity_time_next: i64 = ActivityTimeNext,
        activity_time_last: i64 = ActivityTimeLast, failed_counter: i64 = FailedCounter,
        success_counter: i64 = SuccessCounter, latest_event: i64 = LatestEvent,
        normal_interval: i64 = NormalInterval, kind: i64 = Type,
    }
}

rtorrent_rpc::rows! {
    struct AllFile: FileField {
        path: String = Path, frozen_path: String = FrozenPath, size_bytes: i64 = SizeBytes,
        size_chunks: i64 = SizeChunks, completed_chunks: i64 = CompletedChunks, priority: i64 = Priority,
    }
}

rtorrent_rpc::rows! {
    struct AllPeer: PeerField {
        id: String = Id, address: String = Address, port: i64 = Port, client_version: String = ClientVersion,
        completed_percent: i64 = CompletedPercent, down_rate: i64 = DownRate, up_rate: i64 = UpRate,
        down_total: i64 = DownTotal, up_total: i64 = UpTotal, is_encrypted: bool = IsEncrypted,
        is_incoming: bool = IsIncoming, is_snubbed: bool = IsSnubbed, is_obfuscated: bool = IsObfuscated,
        is_preferred: bool = IsPreferred, is_unwanted: bool = IsUnwanted, peer_rate: i64 = PeerRate,
    }
}

fn decode<T: FromRow>(protocol: Protocol, body: &[u8]) -> Vec<T> {
    T::check().unwrap();
    let mut out = Vec::new();
    rows::decode(
        protocol,
        body,
        &mut RowsInto::<T, _>::new(|r| {
            out.push(r);
            Ok(())
        }),
    )
    .unwrap();
    out
}

#[test]
fn row_structs_cover_every_field_in_order() {
    assert_eq!(AllDownload::FIELDS, DownloadField::ALL);
    assert_eq!(AllTracker::FIELDS, TrackerField::ALL);
    assert_eq!(AllFile::FIELDS, FileField::ALL);
    assert_eq!(AllPeer::FIELDS, PeerField::ALL);
}

#[test]
fn downloads_decode_with_declared_kinds() {
    let mut per_protocol = Vec::new();
    for (p, ext) in BOTH {
        let rows: Vec<AllDownload> = decode(p, &fixture(&format!("d_multicall2_all.{ext}")));
        assert_eq!(rows.len(), 50, "{ext}");
        for r in &rows {
            assert_eq!(r.hash.len(), 40);
            assert!(
                r.hash
                    .chars()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_lowercase())
            );
            assert!(r.size_bytes > 0 && r.chunk_size == 16384);
            if r.is_open {
                assert_eq!(
                    r.bitfield.len() as i64,
                    (r.size_chunks + 7) / 8 * 2,
                    "bitfield is hex, 1 bit per chunk"
                );
                assert_eq!(
                    r.chunks_seen.len() as i64,
                    r.size_chunks * 2,
                    "chunks_seen is 2 hex digits per chunk"
                );
            } else {
                // Closed torrents have no bitfield loaded (like d.complete, spike S1 F5).
                assert_eq!(r.bitfield, "", "{}", r.hash);
            }
            assert!(r.directory.starts_with("/downloads/rec/data/"));
            // Flattened tracker columns (spike F10): one `|`-terminated entry per tracker.
            let urls: Vec<&str> = r.tracker_urls.split_terminator('|').collect();
            assert_eq!(urls.len() as i64, r.tracker_size, "{}", r.tracker_urls);
            let scrape: Vec<&str> = r.tracker_scrape.split_terminator('|').collect();
            assert_eq!(scrape.len(), urls.len());
            assert!(
                scrape
                    .iter()
                    .all(|e| e.split(':').count() == 4
                        && e.split(':').all(|n| n.parse::<i64>().is_ok())),
                "{}",
                r.tracker_scrape
            );
            assert!(
                r.add_time.parse::<u64>().is_ok(),
                "addtime {:?}",
                r.add_time
            );
            assert!(r.queued.is_empty() || r.queued == "1");
        }
        assert!(
            rows.iter().any(|r| r.tracker_size == 2),
            "one torrent has two trackers"
        );
        assert!(
            rows.iter().any(|r| r.queued == "1"),
            "some fixtures are queued"
        );
        per_protocol.push(rows);
    }
    // Recorded a moment apart, so compare only fields that can't change.
    let key = |r: &AllDownload| {
        (
            r.hash.clone(),
            r.name.clone(),
            r.size_bytes,
            r.custom1.clone(),
        )
    };
    let xml: Vec<_> = per_protocol[0].iter().map(key).collect();
    let json: Vec<_> = per_protocol[1].iter().map(key).collect();
    assert_eq!(xml, json, "XML and JSON decode to the same rows");
}

#[test]
fn trackers_files_peers_decode() {
    for (p, ext) in BOTH {
        let t: Vec<AllTracker> = decode(p, &fixture(&format!("t_multicall_all.{ext}")));
        assert_eq!(
            t.len(),
            2,
            "the recorded torrent was given a second tracker"
        );
        assert!(t[0].url.ends_with(".invalid/announce") && t[0].is_enabled);
        assert_eq!(
            (t[1].url.as_str(), t[1].group),
            ("udp://second.invalid:1337/announce", 1)
        );
        let f: Vec<AllFile> = decode(p, &fixture(&format!("f_multicall_all.{ext}")));
        assert!(!f.is_empty() && f.iter().all(|f| f.size_bytes > 0 && f.priority == 1));
        // The test daemon has no peers, so peer kinds are covered by the mock only.
        let peers: Vec<AllPeer> = decode(p, &fixture(&format!("p_multicall_all.{ext}")));
        assert!(peers.is_empty());
    }
}

#[test]
fn tree_decoders_agree_with_streaming() {
    for (p, ext) in BOTH {
        let body = fixture(&format!("d_multicall2_all.{ext}"));
        let tree = match p {
            Protocol::Xml => xmlrpc::decode_response(&body).unwrap(),
            Protocol::Json => jsonrpc::decode_response(&body).unwrap(),
        };
        let mut table = rows::Table::default();
        rows::decode(p, &body, &mut table).unwrap();
        let tree_cells: Vec<rows::OwnedCell> = tree
            .into_array()
            .unwrap()
            .into_iter()
            .flat_map(|r| r.into_array().unwrap())
            .map(|c| match c {
                Value::Int(i) => rows::OwnedCell::Int(i),
                Value::String(s) => rows::OwnedCell::Str(s),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(table.cells, tree_cells, "{ext}");
    }
}

#[test]
fn faults_match_rtorrent() {
    let expect = |r: Result<Value, Error>, code: i64, text: &str| match r {
        Err(Error::Fault { code: c, message }) => {
            assert!(c == code && message.contains(text), "{c} {message}")
        }
        other => panic!("{other:?}"),
    };
    expect(
        xmlrpc::decode_response(&fixture("fault_unknown_hash.xml")),
        -500,
        "info-hash not found",
    );
    expect(
        xmlrpc::decode_response(&fixture("fault_no_method.xml")),
        -506,
        "not defined",
    );
    expect(
        jsonrpc::decode_response(&fixture("fault_unknown_hash.json")),
        -32602,
        "info-hash not found",
    );
    expect(
        jsonrpc::decode_response(&fixture("fault_no_method.json")),
        -32601,
        "method not found",
    );
    assert!(matches!(
        rows::decode_xml(&fixture("fault_no_method.xml"), &mut rows::Table::default()),
        Err(Error::Fault { code: -506, .. })
    ));
}

#[test]
fn mixed_multicalls() {
    let xml = xmlrpc::decode_response(&fixture("multicall_mixed.xml"))
        .unwrap()
        .into_array()
        .unwrap();
    let xml: Vec<_> = xml.into_iter().map(xmlrpc::multicall_item).collect();
    let json = jsonrpc::decode_batch(&fixture("multicall_mixed.json"), 3).unwrap();
    for out in [xml, json] {
        assert_eq!(out[0].as_ref().unwrap(), &Value::from("0.15.7"));
        assert!(matches!(out[1], Err(Error::Fault { .. })));
        assert!(matches!(out[2], Err(Error::Fault { .. })));
    }
}

#[test]
fn globals() {
    let v = xmlrpc::decode_response(&fixture("client_version.xml")).unwrap();
    assert_eq!(v, Value::from("0.15.7"));
    let dht = jsonrpc::decode_response(&fixture("dht_statistics.json")).unwrap();
    assert_eq!(dht.get("dht"), Some(&Value::from("disable")));
}
