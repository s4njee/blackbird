//! Typed rtorrent commands (plan E1.5).
//!
//! Field enums tie every multicall column to its command string and value kind, and the
//! [`rows!`](crate::rows!) macro declares a row struct whose columns *are* that field list,
//! so a poll request and its decoder can't drift apart. Builder functions return [`Call`]s
//! for everything Blackbird sends, with rtorrent's argument quoting applied.

use crate::rows::{Cell, RowSink};
use crate::{Call, Client, Error, Result, Value, rows};

/// The value type a field returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Int,
    Str,
}

/// A multicall column: a getter command with a known value kind.
pub trait Field: Copy + std::fmt::Debug + 'static {
    /// The getter, e.g. `"d.name"`.
    fn command(self) -> &'static str;
    fn kind(self) -> Kind;

    /// The multicall argument form, e.g. `"d.name="`. Commands that already carry their
    /// argument (`"d.custom=addtime"`, `cat=…`) are passed as they are.
    fn arg(self) -> Value {
        let c = self.command();
        Value::String(if c.contains('=') {
            c.to_owned()
        } else {
            format!("{c}=")
        })
    }
}

macro_rules! fields {
    ($(#[$m:meta])* $name:ident { $($(#[$vm:meta])* $variant:ident = $cmd:literal : $kind:ident,)* }) => {
        $(#[$m])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum $name {
            $($(#[$vm])* $variant,)*
        }

        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$variant,)*];
        }

        impl Field for $name {
            fn command(self) -> &'static str {
                match self { $($name::$variant => $cmd,)* }
            }
            fn kind(self) -> Kind {
                match self { $($name::$variant => Kind::$kind,)* }
            }
        }
    };
}

fields!(
    /// `d.*` getters usable in `d.multicall2` (all verified against 0.15.7 in spike S1).
    DownloadField {
        Hash = "d.hash": Str,
        Name = "d.name": Str,
        SizeBytes = "d.size_bytes": Int,
        CompletedBytes = "d.completed_bytes": Int,
        LeftBytes = "d.left_bytes": Int,
        DownRate = "d.down.rate": Int,
        UpRate = "d.up.rate": Int,
        DownTotal = "d.down.total": Int,
        UpTotal = "d.up.total": Int,
        /// Per-mille.
        Ratio = "d.ratio": Int,
        State = "d.state": Int,
        IsOpen = "d.is_open": Int,
        IsActive = "d.is_active": Int,
        Complete = "d.complete": Int,
        IsHashChecking = "d.is_hash_checking": Int,
        Hashing = "d.hashing": Int,
        Message = "d.message": Str,
        PeersComplete = "d.peers_complete": Int,
        PeersAccounted = "d.peers_accounted": Int,
        PeersConnected = "d.peers_connected": Int,
        PeersNotConnected = "d.peers_not_connected": Int,
        /// The ruTorrent-compatible label (Blackbird category).
        Custom1 = "d.custom1": Str,
        LoadDate = "d.load_date": Int,
        CreationDate = "d.creation_date": Int,
        Directory = "d.directory": Str,
        DirectoryBase = "d.directory_base": Str,
        BasePath = "d.base_path": Str,
        ChunkSize = "d.chunk_size": Int,
        SizeChunks = "d.size_chunks": Int,
        CompletedChunks = "d.completed_chunks": Int,
        Bitfield = "d.bitfield": Str,
        ChunksSeen = "d.chunks_seen": Str,
        Priority = "d.priority": Int,
        ThrottleName = "d.throttle_name": Str,
        TimestampStarted = "d.timestamp.started": Int,
        TimestampFinished = "d.timestamp.finished": Int,
        TrackerSize = "d.tracker_size": Int,
        SizeFiles = "d.size_files": Int,
        IsMultiFile = "d.is_multi_file": Int,
        IsPrivate = "d.is_private": Int,
        FreeDiskspace = "d.free_diskspace": Int,
        SkipTotal = "d.skip.total": Int,
        PeersMax = "d.peers_max": Int,
        /// Every tracker's next announce (unix seconds), each followed by `|`.
        TrackerNextAnnounce = "cat=\"$t.multicall=,t.activity_time_next=,cat=|\"": Str,
        /// ruTorrent's add time (`d.custom=addtime`), a decimal string.
        AddTime = "d.custom=addtime": Str,
        /// Blackbird queue position (E10), a decimal string or empty.
        QueuePosition = "d.custom=rstorrent.qpos": Str,
        /// `"1"` while the torrent waits in Blackbird's queue (E10).
        Queued = "d.custom=rstorrent.queued": Str,
        /// `"1"` when Blackbird itself paused the torrent (spike S1 F6).
        PausedByRstorrent = "d.custom=rstorrent.paused": Str,
        /// `"1"` when the torrent bypasses Blackbird's queue (E10.3).
        Forced = "d.custom=rstorrent.forced": Str,
        /// Every tracker URL, each followed by `|` (spike F10).
        TrackerUrls = "cat=\"$t.multicall=,t.url=,cat=|\"": Str,
        /// `enabled:seeders:leechers:failures|` per tracker: the last scrape plus failed
        /// announces since the last success (spike F10).
        TrackerScrape = "cat=\"$t.multicall=,t.is_enabled=,cat=:,t.scrape_complete=,cat=:,t.scrape_incomplete=,cat=:,t.failed_counter=,cat=|\"": Str,
        /// Tags, a sorted comma-separated list (docs/spec/tags.md, plan E29.2).
        Tags = "d.custom=rstorrent.tags": Str,
        /// Share limits, a JSON object (docs/spec/share-limits.md, plan E31.1).
        Limits = "d.custom=rstorrent.limits": Str,
    }
);

fields!(
    /// `t.*` getters usable in `t.multicall`.
    TrackerField {
        Url = "t.url": Str,
        Group = "t.group": Int,
        IsEnabled = "t.is_enabled": Int,
        IsBusy = "t.is_busy": Int,
        ScrapeComplete = "t.scrape_complete": Int,
        ScrapeIncomplete = "t.scrape_incomplete": Int,
        ScrapeDownloaded = "t.scrape_downloaded": Int,
        ActivityTimeNext = "t.activity_time_next": Int,
        ActivityTimeLast = "t.activity_time_last": Int,
        FailedCounter = "t.failed_counter": Int,
        SuccessCounter = "t.success_counter": Int,
        LatestEvent = "t.latest_event": Int,
        NormalInterval = "t.normal_interval": Int,
        Type = "t.type": Int,
    }
);

fields!(
    /// `f.*` getters usable in `f.multicall`.
    FileField {
        Path = "f.path": Str,
        FrozenPath = "f.frozen_path": Str,
        SizeBytes = "f.size_bytes": Int,
        SizeChunks = "f.size_chunks": Int,
        CompletedChunks = "f.completed_chunks": Int,
        Priority = "f.priority": Int,
    }
);

fields!(
    /// `p.*` getters usable in `p.multicall`.
    PeerField {
        Id = "p.id": Str,
        Address = "p.address": Str,
        Port = "p.port": Int,
        ClientVersion = "p.client_version": Str,
        CompletedPercent = "p.completed_percent": Int,
        DownRate = "p.down_rate": Int,
        UpRate = "p.up_rate": Int,
        DownTotal = "p.down_total": Int,
        UpTotal = "p.up_total": Int,
        IsEncrypted = "p.is_encrypted": Int,
        IsIncoming = "p.is_incoming": Int,
        IsSnubbed = "p.is_snubbed": Int,
        IsObfuscated = "p.is_obfuscated": Int,
        IsPreferred = "p.is_preferred": Int,
        IsUnwanted = "p.is_unwanted": Int,
        /// The peer's own estimated download rate.
        PeerRate = "p.peer_rate": Int,
    }
);

/// A Rust type a cell can decode into.
pub trait FromCell: Sized {
    const KIND: Kind;
    fn from_cell(cell: Cell<'_>) -> Result<Self>;
}

impl FromCell for i64 {
    const KIND: Kind = Kind::Int;
    fn from_cell(cell: Cell<'_>) -> Result<Self> {
        cell.int()
    }
}

impl FromCell for u64 {
    const KIND: Kind = Kind::Int;
    fn from_cell(cell: Cell<'_>) -> Result<Self> {
        let i = cell.int()?;
        u64::try_from(i)
            .map_err(|_| Error::decode(format!("expected a non-negative integer, got {i}")))
    }
}

impl FromCell for bool {
    const KIND: Kind = Kind::Int;
    fn from_cell(cell: Cell<'_>) -> Result<Self> {
        Ok(cell.int()? != 0)
    }
}

impl FromCell for String {
    const KIND: Kind = Kind::Str;
    fn from_cell(cell: Cell<'_>) -> Result<Self> {
        cell.str().map(str::to_owned)
    }
}

/// A struct decodable from one multicall row. Implement it with [`rows!`](crate::rows!).
pub trait FromRow: Default {
    type Field: Field;
    /// The columns, in order: also the request's field list.
    const FIELDS: &'static [Self::Field];
    /// Each column's Rust type kind, in order (checked against the field kinds in tests).
    const KINDS: &'static [Kind];
    fn set(&mut self, col: usize, cell: Cell<'_>) -> Result<()>;

    /// Field kinds and Rust types agree.
    fn check() -> Result<()> {
        for (f, k) in Self::FIELDS.iter().zip(Self::KINDS) {
            if f.kind() != *k {
                return Err(Error::decode(format!(
                    "{} returns {:?} but the row field is {k:?}",
                    f.command(),
                    f.kind()
                )));
            }
        }
        Ok(())
    }
}

/// Declare a row struct whose fields map to multicall columns:
///
/// ```
/// rtorrent_rpc::rows! {
///     /// What the T2 poll needs.
///     pub struct Slim: rtorrent_rpc::cmd::DownloadField {
///         pub hash: String = Hash,
///         pub down_rate: i64 = DownRate,
///         pub active: bool = IsActive,
///     }
/// }
/// ```
#[macro_export]
macro_rules! rows {
    ($(#[$m:meta])* $vis:vis struct $name:ident : $field_ty:ty {
        $($(#[$fm:meta])* $fvis:vis $field:ident : $ty:ty = $variant:ident),* $(,)?
    }) => {
        $(#[$m])*
        #[derive(Debug, Clone, Default, PartialEq)]
        $vis struct $name {
            $($(#[$fm])* $fvis $field: $ty,)*
        }

        impl $crate::cmd::FromRow for $name {
            type Field = $field_ty;
            const FIELDS: &'static [Self::Field] = &[$(<$field_ty>::$variant,)*];
            const KINDS: &'static [$crate::cmd::Kind] = &[$(<$ty as $crate::cmd::FromCell>::KIND,)*];

            fn set(&mut self, col: usize, cell: $crate::rows::Cell<'_>) -> $crate::Result<()> {
                let mut i = 0usize;
                $(
                    if col == i {
                        self.$field = <$ty as $crate::cmd::FromCell>::from_cell(cell)?;
                        return Ok(());
                    }
                    i += 1;
                )*
                let _ = i;
                Err($crate::Error::Decode(format!("unexpected column {col}")))
            }
        }
    };
}

/// A [`RowSink`] that builds `T` rows and hands each to a callback.
pub struct RowsInto<T, F> {
    current: T,
    each: F,
}

impl<T: FromRow, F: FnMut(T) -> Result<()>> RowsInto<T, F> {
    pub fn new(each: F) -> Self {
        RowsInto {
            current: T::default(),
            each,
        }
    }
}

impl<T: FromRow, F: FnMut(T) -> Result<()>> RowSink for RowsInto<T, F> {
    fn cell(&mut self, col: usize, cell: Cell<'_>) -> Result<()> {
        self.current.set(col, cell)
    }

    fn end_row(&mut self, cols: usize) -> Result<()> {
        if cols != T::FIELDS.len() {
            return Err(Error::decode(format!(
                "row has {cols} cells, expected {}",
                T::FIELDS.len()
            )));
        }
        (self.each)(std::mem::take(&mut self.current))
    }
}

fn field_args<F: Field>(fields: &[F]) -> impl Iterator<Item = Value> + '_ {
    fields.iter().map(|f| f.arg())
}

/// Quote a value for rtorrent's command syntax (`d.custom1.set="Linux ISOs"`). Unquoted
/// spaces fail with "Junk at end of input" (spike S1, F7).
pub fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn target(hash: &str) -> Value {
    Value::from(hash)
}

/// `d.*` commands.
pub mod d {
    use super::*;

    /// `d.multicall2 "" <view> <fields…>`.
    pub fn multicall2(view: &str, fields: &[DownloadField]) -> Call {
        let mut params = vec![Value::from(""), Value::from(view)];
        params.extend(field_args(fields));
        Call::new("d.multicall2", params)
    }

    /// One field of one download. Fields that carry an argument (`d.custom=key`, `cat=…`)
    /// only work inside a multicall; use [`custom`] for custom values.
    pub fn get(hash: &str, field: DownloadField) -> Call {
        debug_assert!(
            !field.command().contains('='),
            "{field:?} only works in a multicall"
        );
        Call::new(field.command(), vec![target(hash)])
    }

    macro_rules! actions {
        ($($(#[$m:meta])* $fn:ident = $cmd:literal,)*) => {
            $($(#[$m])* pub fn $fn(hash: &str) -> Call { Call::new($cmd, vec![target(hash)]) })*
        };
    }
    actions! {
        start = "d.start",
        stop = "d.stop",
        /// Inactive but open; `resume` reverses it.
        pause = "d.pause",
        resume = "d.resume",
        open = "d.open",
        close = "d.close",
        /// Remove from rtorrent (data stays on disk).
        erase = "d.erase",
        check_hash = "d.check_hash",
        tracker_announce = "d.tracker_announce",
        /// Apply `f.priority.set` changes.
        update_priorities = "d.update_priorities",
    }

    /// A single-download call for any field, including `d.custom=key` ones (not `cat=…`).
    pub fn field_call(hash: &str, field: DownloadField) -> Call {
        match field.command().split_once('=') {
            Some((method, arg)) if method.starts_with("d.") => {
                Call::new(method, vec![target(hash), Value::from(arg)])
            }
            _ => Call::new(field.command(), vec![target(hash)]),
        }
    }

    pub fn custom(hash: &str, key: &str) -> Call {
        Call::new("d.custom", vec![target(hash), Value::from(key)])
    }

    pub fn custom_set(hash: &str, key: &str, value: &str) -> Call {
        Call::new(
            "d.custom.set",
            vec![target(hash), Value::from(key), Value::from(value)],
        )
    }

    /// The ruTorrent-compatible label (Blackbird category).
    pub fn custom1_set(hash: &str, label: &str) -> Call {
        Call::new("d.custom1.set", vec![target(hash), Value::from(label)])
    }

    /// For multi-file torrents rtorrent appends the torrent name; see [`directory_base_set`].
    pub fn directory_set(hash: &str, dir: &str) -> Call {
        Call::new("d.directory.set", vec![target(hash), Value::from(dir)])
    }

    /// The exact base directory, no name appended.
    pub fn directory_base_set(hash: &str, dir: &str) -> Call {
        Call::new("d.directory_base.set", vec![target(hash), Value::from(dir)])
    }

    /// 0 off, 1 low, 2 normal, 3 high.
    pub fn priority_set(hash: &str, priority: i64) -> Call {
        Call::new("d.priority.set", vec![target(hash), Value::Int(priority)])
    }

    pub fn throttle_name_set(hash: &str, name: &str) -> Call {
        Call::new("d.throttle_name.set", vec![target(hash), Value::from(name)])
    }

    pub fn tracker_insert(hash: &str, group: i64, url: &str) -> Call {
        Call::new(
            "d.tracker.insert",
            vec![
                target(hash),
                Value::from(group.to_string()),
                Value::from(url),
            ],
        )
    }
}

/// `t.*` commands.
pub mod t {
    use super::*;

    pub fn multicall(hash: &str, fields: &[TrackerField]) -> Call {
        let mut params = vec![target(hash), Value::from("")];
        params.extend(field_args(fields));
        Call::new("t.multicall", params)
    }

    pub fn is_enabled_set(hash: &str, index: usize, enabled: bool) -> Call {
        Call::new(
            "t.is_enabled.set",
            vec![
                Value::from(format!("{hash}:t{index}")),
                Value::Int(enabled as i64),
            ],
        )
    }
}

/// File download priority (`f.priority`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilePriority {
    Skip = 0,
    Normal = 1,
    High = 2,
}

/// `f.*` commands.
pub mod f {
    use super::*;

    pub fn multicall(hash: &str, fields: &[FileField]) -> Call {
        let mut params = vec![target(hash), Value::from("")];
        params.extend(field_args(fields));
        Call::new("f.multicall", params)
    }

    /// Takes effect after [`d::update_priorities`].
    pub fn priority_set(hash: &str, index: usize, priority: FilePriority) -> Call {
        Call::new(
            "f.priority.set",
            vec![
                Value::from(format!("{hash}:f{index}")),
                Value::Int(priority as i64),
            ],
        )
    }
}

/// `p.*` commands. Peers are addressed by `p.id`.
pub mod p {
    use super::*;

    pub fn multicall(hash: &str, fields: &[PeerField]) -> Call {
        let mut params = vec![target(hash), Value::from("")];
        params.extend(field_args(fields));
        Call::new("p.multicall", params)
    }

    pub fn banned_set(hash: &str, peer_id: &str, banned: bool) -> Call {
        Call::new(
            "p.banned.set",
            vec![
                Value::from(format!("{hash}:p{peer_id}")),
                Value::Int(banned as i64),
            ],
        )
    }

    pub fn disconnect(hash: &str, peer_id: &str) -> Call {
        Call::new(
            "p.disconnect",
            vec![Value::from(format!("{hash}:p{peer_id}"))],
        )
    }
}

/// Settings applied while loading a torrent, as rtorrent commands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadOption {
    /// `d.directory.set` (rtorrent appends the name for multi-file torrents).
    Directory(String),
    /// `d.directory_base.set`: exactly this directory.
    DirectoryBase(String),
    /// `d.custom1.set`: the category.
    Label(String),
    /// `d.custom.set=key,value`.
    Custom(String, String),
    /// `d.priority.set`.
    Priority(i64),
}

impl LoadOption {
    pub fn to_command(&self) -> String {
        match self {
            LoadOption::Directory(d) => format!("d.directory.set={}", quote(d)),
            LoadOption::DirectoryBase(d) => format!("d.directory_base.set={}", quote(d)),
            LoadOption::Label(l) => format!("d.custom1.set={}", quote(l)),
            LoadOption::Custom(k, v) => format!("d.custom.set={},{}", quote(k), quote(v)),
            LoadOption::Priority(p) => format!("d.priority.set={p}"),
        }
    }
}

/// `load.*` commands.
pub mod load {
    use super::*;

    fn with_options(mut params: Vec<Value>, options: &[LoadOption]) -> Vec<Value> {
        params.extend(options.iter().map(|o| Value::String(o.to_command())));
        params
    }

    /// Load `.torrent` bytes (sent as `<base64>`, so always over XML-RPC).
    pub fn raw(torrent: impl Into<Vec<u8>>, start: bool, options: &[LoadOption]) -> Call {
        let method = if start { "load.raw_start" } else { "load.raw" };
        Call::new(
            method,
            with_options(vec![Value::from(""), Value::base64(torrent)], options),
        )
    }

    /// Load a magnet link, URL or daemon-side path.
    pub fn uri(uri: &str, start: bool, options: &[LoadOption]) -> Call {
        let method = if start { "load.start" } else { "load.normal" };
        Call::new(
            method,
            with_options(vec![Value::from(""), Value::from(uri)], options),
        )
    }
}

/// `throttle.*` commands. Rates are bytes/s; 0 means unlimited (spike S1, F1).
pub mod throttle {
    use super::*;

    /// Define (or redefine) a named throttle group. rtorrent wants the KiB/s value as a
    /// string, and named groups only act while a global cap is set.
    pub fn down_group(name: &str, kib_per_sec: u64) -> Call {
        Call::new(
            "throttle.down",
            vec![
                Value::from(""),
                Value::from(name),
                Value::from(kib_per_sec.to_string()),
            ],
        )
    }

    pub fn up_group(name: &str, kib_per_sec: u64) -> Call {
        Call::new(
            "throttle.up",
            vec![
                Value::from(""),
                Value::from(name),
                Value::from(kib_per_sec.to_string()),
            ],
        )
    }

    pub fn global_down_max_rate_set(bytes_per_sec: i64) -> Call {
        Call::new(
            "throttle.global_down.max_rate.set",
            vec![Value::from(""), Value::Int(bytes_per_sec)],
        )
    }

    pub fn global_up_max_rate_set(bytes_per_sec: i64) -> Call {
        Call::new(
            "throttle.global_up.max_rate.set",
            vec![Value::from(""), Value::Int(bytes_per_sec)],
        )
    }

    macro_rules! getters {
        ($($fn:ident = $cmd:literal,)*) => { $(pub fn $fn() -> Call { Call::new($cmd, vec![]) })* };
    }
    getters! {
        global_down_max_rate = "throttle.global_down.max_rate",
        global_up_max_rate = "throttle.global_up.max_rate",
        global_down_rate = "throttle.global_down.rate",
        global_up_rate = "throttle.global_up.rate",
        global_down_total = "throttle.global_down.total",
        global_up_total = "throttle.global_up.total",
    }
}

/// `view.*` commands. Filters use rtorrent's `cmd=` syntax; the rc-file `((cmd))` form
/// evaluates false over RPC (spike S2).
pub mod view {
    use super::*;

    pub fn add(name: &str) -> Call {
        Call::new("view.add", vec![Value::from(""), Value::from(name)])
    }

    pub fn filter(name: &str, expr: &str) -> Call {
        Call::new(
            "view.filter",
            vec![Value::from(""), Value::from(name), Value::from(expr)],
        )
    }

    pub fn filter_all(name: &str) -> Call {
        Call::new("view.filter_all", vec![Value::from(""), Value::from(name)])
    }

    pub fn size(name: &str) -> Call {
        Call::new("view.size", vec![Value::from(""), Value::from(name)])
    }
}

/// Global getters.
pub mod system {
    use super::*;

    pub fn client_version() -> Call {
        Call::new("system.client_version", vec![])
    }

    pub fn library_version() -> Call {
        Call::new("system.library_version", vec![])
    }

    /// The daemon variable recording whether rtorrent's seeding ratio group
    /// is on (docs/spec/automation.md); a fault means off.
    pub const RATIO_ENABLED: &str = "rstorrent.ratio.enabled";

    /// The ratio group's values: minimum and maximum ratio in percent, upload threshold in bytes.
    pub const RATIO_MIN: &str = "group2.seeding.ratio.min";
    pub const RATIO_UPLOAD: &str = "group2.seeding.ratio.upload";
    pub const RATIO_MAX: &str = "group2.seeding.ratio.max";

    /// Turn the seeding ratio group on or off and record it, as one multicall.
    /// The first call faults when the variable exists already; only the
    /// other two count.
    pub fn seeding_ratio_switch(on: bool) -> Vec<Call> {
        vec![
            Call::new(
                "method.insert",
                vec![
                    Value::from(""),
                    Value::from(RATIO_ENABLED),
                    Value::from("value"),
                    Value::Int(0),
                ],
            ),
            Call::new(
                if on {
                    "group.seeding.ratio.enable"
                } else {
                    "group.seeding.ratio.disable"
                },
                vec![Value::from("")],
            ),
            Call::new(
                format!("{RATIO_ENABLED}.set"),
                vec![Value::from(""), Value::Int(on as i64)],
            ),
        ]
    }

    pub fn dht_statistics() -> Call {
        Call::new("dht.statistics", vec![])
    }

    /// Peer exchange on/off.
    pub fn pex() -> Call {
        Call::new("protocol.pex", vec![])
    }

    pub fn listen_port() -> Call {
        Call::new("network.listen.port", vec![])
    }
}

impl Client {
    /// Run a call.
    pub async fn run(&self, call: &Call) -> Result<Value> {
        self.call(&call.method, call.params.clone()).await
    }

    /// Run a multicall-shaped call, streaming its rows into `sink`; returns the row count.
    pub async fn rows_into(&self, call: &Call, sink: &mut impl RowSink) -> Result<usize> {
        self.call_with(self.protocol(), &call.method, &call.params, |p, body| {
            rows::decode(p, body, sink)
        })
        .await
    }

    /// `d.multicall2` over `view`, decoded into `T` (its fields are the request's columns).
    pub async fn downloads<T: FromRow<Field = DownloadField>>(&self, view: &str) -> Result<Vec<T>> {
        self.collect(&d::multicall2(view, T::FIELDS)).await
    }

    pub async fn trackers<T: FromRow<Field = TrackerField>>(&self, hash: &str) -> Result<Vec<T>> {
        self.collect(&t::multicall(hash, T::FIELDS)).await
    }

    pub async fn files<T: FromRow<Field = FileField>>(&self, hash: &str) -> Result<Vec<T>> {
        self.collect(&f::multicall(hash, T::FIELDS)).await
    }

    pub async fn peers<T: FromRow<Field = PeerField>>(&self, hash: &str) -> Result<Vec<T>> {
        self.collect(&p::multicall(hash, T::FIELDS)).await
    }

    async fn collect<T: FromRow>(&self, call: &Call) -> Result<Vec<T>> {
        debug_assert!(T::check().is_ok(), "{:?}", T::check());
        let mut out = Vec::new();
        self.rows_into(
            call,
            &mut RowsInto::<T, _>::new(|row| {
                out.push(row);
                Ok(())
            }),
        )
        .await?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    crate::rows! {
        struct Slim: DownloadField {
            hash: String = Hash,
            rate: u64 = DownRate,
            active: bool = IsActive,
            message: String = Message,
        }
    }

    crate::rows! {
        struct WrongKind: DownloadField {
            name: i64 = Name,
        }
    }

    #[test]
    fn rows_macro_builds_field_list_and_decoder() {
        assert_eq!(
            Slim::FIELDS,
            &[
                DownloadField::Hash,
                DownloadField::DownRate,
                DownloadField::IsActive,
                DownloadField::Message
            ]
        );
        assert!(Slim::check().is_ok());
        assert!(WrongKind::check().is_err());
        let mut got = Vec::new();
        let mut sink = RowsInto::<Slim, _>::new(|r| {
            got.push(r);
            Ok(())
        });
        for (col, cell) in [Cell::Str("AA"), Cell::Int(5), Cell::Int(1), Cell::Str("")]
            .into_iter()
            .enumerate()
        {
            sink.cell(col, cell).unwrap();
        }
        sink.end_row(4).unwrap();
        assert!(sink.end_row(3).is_err());
        assert_eq!(
            got,
            vec![Slim {
                hash: "AA".into(),
                rate: 5,
                active: true,
                message: "".into()
            }]
        );
    }

    #[test]
    fn every_field_has_a_unique_command() {
        let mut seen = std::collections::HashSet::new();
        for f in DownloadField::ALL {
            assert!(seen.insert(f.command()), "{f:?}");
            assert!(f.command().starts_with("d.") || f.command().starts_with("cat="));
        }
        assert_eq!(
            DownloadField::AddTime.arg(),
            Value::from("d.custom=addtime")
        );
        assert_eq!(DownloadField::Name.arg(), Value::from("d.name="));
        assert!(
            TrackerField::ALL
                .iter()
                .all(|f| f.command().starts_with("t."))
        );
        assert!(FileField::ALL.iter().all(|f| f.command().starts_with("f.")));
        assert!(PeerField::ALL.iter().all(|f| f.command().starts_with("p.")));
    }

    #[test]
    fn builders_follow_rtorrent_conventions() {
        let c = d::multicall2("main", &[DownloadField::Hash, DownloadField::Name]);
        assert_eq!(
            c.params,
            vec![
                Value::from(""),
                Value::from("main"),
                Value::from("d.hash="),
                Value::from("d.name=")
            ]
        );
        assert_eq!(
            f::priority_set("AB", 3, FilePriority::High).params,
            vec![Value::from("AB:f3"), Value::Int(2)]
        );
        assert_eq!(
            t::is_enabled_set("AB", 1, false).params[0],
            Value::from("AB:t1")
        );
        assert_eq!(
            throttle::global_up_max_rate_set(1024).params,
            vec![Value::from(""), Value::Int(1024)]
        );
        let l = load::raw(
            vec![1, 2],
            true,
            &[
                LoadOption::Label("Linux ISOs".into()),
                LoadOption::Custom("addtime".into(), "1".into()),
            ],
        );
        assert_eq!(l.method, "load.raw_start");
        assert_eq!(l.params[1], Value::base64(vec![1, 2]));
        assert_eq!(l.params[2], Value::from(r#"d.custom1.set="Linux ISOs""#));
        assert_eq!(l.params[3], Value::from(r#"d.custom.set="addtime","1""#));
        assert_eq!(load::uri("magnet:?xt=x", false, &[]).method, "load.normal");
    }

    #[test]
    fn field_calls() {
        assert_eq!(
            d::field_call("AB", DownloadField::Name),
            Call::new("d.name", vec![Value::from("AB")])
        );
        assert_eq!(
            d::field_call("AB", DownloadField::Queued),
            Call::new(
                "d.custom",
                vec![Value::from("AB"), Value::from("rstorrent.queued")]
            )
        );
    }

    #[test]
    fn quoting() {
        assert_eq!(quote("Linux ISOs"), r#""Linux ISOs""#);
        assert_eq!(quote(r#"a"b\c"#), r#""a\"b\\c""#);
    }
}
