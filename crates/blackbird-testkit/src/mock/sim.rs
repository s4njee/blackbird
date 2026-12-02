use std::collections::HashMap;
use std::time::{Duration, Instant};

use rtorrent_rpc::Value;

use crate::names;

/// Mirrors what rtorrent's view of one download needs to answer `d.*`, `t.*`, `f.*`, `p.*`.
#[derive(Debug, Clone)]
pub struct SimTorrent {
    pub hash: String,
    pub name: String,
    pub size_bytes: i64,
    pub chunk_size: i64,
    pub completed_bytes: i64,
    /// `d.state`: 1 started, 0 stopped.
    pub state: i64,
    pub is_open: bool,
    /// `d.is_active`: false while paused or stopped.
    pub is_active: bool,
    /// Seconds of hash checking left; > 0 means `d.is_hash_checking = 1`.
    pub hashing_left: f64,
    pub down_rate: i64,
    pub up_rate: i64,
    /// Typical rates this torrent swings around while active (0 = no peers, i.e. stalled).
    pub base_down: i64,
    pub base_up: i64,
    pub down_total: i64,
    pub up_total: i64,
    pub peers_complete: i64,
    pub peers_accounted: i64,
    pub message: String,
    /// `d.ignore_commands`: set by the ratio group's command so it won't act twice.
    pub ignore_commands: bool,
    pub custom1: String,
    pub custom: HashMap<String, String>,
    pub load_date: i64,
    pub creation_date: i64,
    pub directory: String,
    pub priority: i64,
    pub throttle_name: String,
    pub timestamp_started: i64,
    pub timestamp_finished: i64,
    pub trackers: Vec<SimTracker>,
    pub files: Vec<SimFile>,
}

#[derive(Debug, Clone)]
pub struct SimTracker {
    pub url: String,
    pub group: i64,
    pub enabled: bool,
    pub scrape_complete: i64,
    pub scrape_incomplete: i64,
    pub failed: i64,
    pub success: i64,
    pub next_announce: i64,
}

#[derive(Debug, Clone)]
pub struct SimFile {
    pub path: String,
    pub size_bytes: i64,
    pub priority: i64,
}

impl SimTorrent {
    pub fn complete(&self) -> bool {
        self.size_bytes > 0 && self.completed_bytes >= self.size_bytes
    }

    pub fn size_chunks(&self) -> i64 {
        (self.size_bytes + self.chunk_size - 1) / self.chunk_size.max(1)
    }

    pub fn completed_chunks(&self) -> i64 {
        if self.complete() {
            self.size_chunks()
        } else {
            self.completed_bytes / self.chunk_size.max(1)
        }
    }

    pub fn ratio_permille(&self) -> i64 {
        if self.completed_bytes == 0 {
            0
        } else {
            self.up_total * 1000 / self.completed_bytes
        }
    }

    pub(crate) fn is_hashing(&self) -> bool {
        self.hashing_left > 0.0
    }

    /// A torrent added from a magnet link with no metadata yet.
    pub fn magnet(hash: String, name: String, now: i64) -> Self {
        Self::blank(hash, name, 0, 16 * 1024, now)
    }

    pub fn blank(hash: String, name: String, size_bytes: i64, chunk_size: i64, now: i64) -> Self {
        SimTorrent {
            files: vec![SimFile {
                path: name.clone(),
                size_bytes,
                priority: 1,
            }],
            hash,
            name,
            size_bytes,
            chunk_size,
            completed_bytes: 0,
            state: 0,
            is_open: false,
            is_active: false,
            hashing_left: 0.0,
            down_rate: 0,
            up_rate: 0,
            base_down: 0,
            base_up: 0,
            down_total: 0,
            up_total: 0,
            peers_complete: 0,
            peers_accounted: 0,
            message: String::new(),
            ignore_commands: false,
            custom1: String::new(),
            custom: HashMap::new(),
            load_date: now,
            creation_date: now,
            directory: "/downloads".into(),
            priority: 2,
            throttle_name: String::new(),
            timestamp_started: 0,
            timestamp_finished: 0,
            trackers: Vec::new(),
        }
    }
}

/// Global daemon state (`throttle.*`, `network.*`, `dht.*`).
#[derive(Debug, Clone)]
pub struct Globals {
    pub down_max: i64,
    pub up_max: i64,
    pub down_total: i64,
    pub up_total: i64,
    pub listen_port: i64,
    pub dht_nodes: i64,
    /// Daemon settings with plain getters and `.set` setters (E9.1).
    pub settings: std::collections::BTreeMap<&'static str, Value>,
    /// Named throttle groups: name → (down KiB/s, up KiB/s).
    pub throttles: std::collections::BTreeMap<String, (i64, i64)>,
    pub dht_mode: String,
    pub encryption: Vec<String>,
    /// Variables created with `method.insert` (value or string), by name.
    pub variables: std::collections::BTreeMap<String, Value>,
    /// `simple` methods created with `method.insert`: name → body. The mock
    /// records them but can't run rtorrent's command language.
    pub methods: std::collections::BTreeMap<String, String>,
    /// `method.set_key` handlers: (event, key) → command.
    pub handlers: std::collections::BTreeMap<(String, String), String>,
    /// Whether the seeding ratio group's schedule is installed
    /// (`group.seeding.ratio.enable`); rtorrent can't report it.
    pub ratio_enabled: bool,
    /// Forces every peer's `p.is_incoming` (set with the mock-only `mock.incoming.set`
    /// 0 or 1; -1 goes back to a random mix), for port-check tests (E32.3).
    pub incoming: Option<bool>,
}

/// Settings the mock exposes like rtorrent 0.15.7 does, with its defaults.
pub fn default_settings() -> std::collections::BTreeMap<&'static str, Value> {
    [
        ("network.port_range", Value::from("51413-51413")),
        ("network.port_random", Value::Int(0)),
        ("throttle.max_peers.normal", Value::Int(200)),
        ("throttle.max_peers.seed", Value::Int(-1)),
        ("throttle.max_uploads", Value::Int(50)),
        ("throttle.max_uploads.global", Value::Int(0)),
        ("throttle.max_downloads.global", Value::Int(0)),
        ("directory.default", Value::from("/downloads")),
        ("protocol.pex", Value::Int(1)),
        // The seeding ratio group, with rtorrent's defaults (percent and bytes).
        ("group2.seeding.ratio.min", Value::Int(200)),
        ("group2.seeding.ratio.max", Value::Int(300)),
        ("group2.seeding.ratio.upload", Value::Int(20 << 20)),
    ]
    .into_iter()
    .collect()
}

/// The simulated daemon.
pub struct Sim {
    /// What `system.client_version` / `system.library_version` report.
    pub version: String,
    /// Custom views (`view.add`): name → (filter, members as of the last `view.filter_all`).
    pub views: HashMap<String, (String, Vec<String>)>,
    /// `execute.throw` / `execute.nothrow` calls, recorded instead of run.
    pub executed: Vec<Vec<String>>,
    /// Peers banned or disconnected (`HASH:pID` targets); they no longer appear.
    pub dropped_peers: Vec<String>,
    pub torrents: Vec<SimTorrent>,
    index: HashMap<String, usize>,
    pub globals: Globals,
    rng: fastrand::Rng,
    last_tick: Instant,
    /// How often the ratio group runs while enabled. rtorrent runs it every
    /// 60 s; the mock defaults to every second so tests don't wait.
    pub ratio_every: Duration,
    ratio_checked: Instant,
    epoch: i64,
    started: Instant,
    /// A frozen sim's clock stands still and its rates never change (`mock --frozen`), so
    /// screenshots of a console attached to it come out the same every time (E38.1).
    frozen: bool,
}

impl Sim {
    pub fn empty(seed: u64) -> Self {
        Sim {
            version: "0.15.7".into(),
            views: HashMap::new(),
            executed: Vec::new(),
            dropped_peers: Vec::new(),
            torrents: Vec::new(),
            index: HashMap::new(),
            globals: Globals {
                down_max: 0,
                up_max: 0,
                down_total: 0,
                up_total: 0,
                listen_port: 51413,
                dht_nodes: 412,
                settings: default_settings(),
                throttles: Default::default(),
                dht_mode: "auto".into(),
                encryption: Vec::new(),
                variables: Default::default(),
                methods: Default::default(),
                handlers: Default::default(),
                ratio_enabled: false,
                incoming: None,
            },
            ratio_every: Duration::from_secs(1),
            ratio_checked: Instant::now(),
            rng: fastrand::Rng::with_seed(seed),
            last_tick: Instant::now(),
            epoch: unix_now(),
            started: Instant::now(),
            frozen: false,
        }
    }

    /// `n` torrents covering every status Blackbird derives (plan §3.4).
    pub fn generate(n: usize, seed: u64) -> Self {
        Self::generate_with(n, seed, None)
    }

    /// Like [`Sim::generate`]; with `frozen_at`, the clock is fixed at that Unix time and the
    /// torrents keep the rates of a few simulated seconds of activity forever.
    pub fn generate_with(n: usize, seed: u64, frozen_at: Option<i64>) -> Self {
        let mut sim = Sim::empty(seed);
        if let Some(epoch) = frozen_at {
            sim.epoch = epoch;
            sim.frozen = true;
        }
        let now = sim.now();
        for i in 0..n {
            let t = sim.random_torrent(i, now);
            sim.insert(t);
        }
        if sim.frozen {
            for _ in 0..5 {
                sim.advance(1.0);
            }
        }
        sim
    }

    fn random_torrent(&mut self, i: usize, now: i64) -> SimTorrent {
        let rng = &mut self.rng;
        let mut hash = String::with_capacity(40);
        for _ in 0..40 {
            hash.push(
                char::from_digit(rng.u32(..16), 16)
                    .unwrap()
                    .to_ascii_uppercase(),
            );
        }
        let category = *rng.choice(names::CATEGORIES.iter()).unwrap();
        let name = names::name_for(rng, category, i);
        let chunk_size = 1i64 << rng.u32(16..25); // 64 KiB .. 16 MiB
        let size_bytes = rng.i64(chunk_size..chunk_size * 4000);
        let mut t = SimTorrent::blank(hash, name.clone(), size_bytes, chunk_size, now);
        t.custom1 = category.to_owned();
        t.load_date = now - rng.i64(0..90 * 86_400);
        t.creation_date = t.load_date - rng.i64(0..365 * 86_400);
        t.custom.insert("addtime".into(), t.load_date.to_string());
        t.directory = format!(
            "/downloads/{}",
            if category.is_empty() {
                "misc"
            } else {
                category
            }
        );

        let n_files = if rng.u8(..4) == 0 { rng.usize(2..8) } else { 1 };
        t.files = (0..n_files)
            .map(|f| SimFile {
                path: if n_files == 1 {
                    name.clone()
                } else {
                    format!("part_{f:02}.bin")
                },
                size_bytes: size_bytes / n_files as i64,
                priority: if rng.u8(..10) == 0 { 0 } else { 1 },
            })
            .collect();
        // Like rtorrent, a multi-file torrent's directory is its own folder.
        if n_files > 1 {
            t.directory = format!("{}/{}", t.directory, name);
        }

        let primary = names::TRACKERS[names::tracker_index(rng)];
        t.trackers.push(SimTracker {
            url: format!("https://{primary}/announce"),
            group: 0,
            enabled: true,
            scrape_complete: rng.i64(0..2000),
            scrape_incomplete: rng.i64(0..400),
            failed: 0,
            success: rng.i64(1..200),
            next_announce: now + rng.i64(60..1800),
        });
        if rng.bool() {
            t.trackers.push(SimTracker {
                url: "udp://tracker.opentrackr.org:1337/announce".into(),
                group: 1,
                enabled: true,
                scrape_complete: rng.i64(0..500),
                scrape_incomplete: rng.i64(0..100),
                failed: rng.i64(0..3),
                success: rng.i64(0..50),
                next_announce: now + rng.i64(60..1800),
            });
        }

        // Status mix, in percent.
        let roll = rng.u8(..100);
        let started = |t: &mut SimTorrent| {
            t.state = 1;
            t.is_open = true;
            t.is_active = true;
            t.timestamp_started = now - 3600;
        };
        match roll {
            0..=29 => {
                // seeding; about a third actually uploading
                t.completed_bytes = size_bytes;
                started(&mut t);
                t.base_up = if rng.u8(..3) == 0 {
                    rng.i64(10_000..4_000_000)
                } else {
                    0
                };
                t.up_total = size_bytes * rng.i64(0..400) / 100;
                t.timestamp_finished = now - rng.i64(3600..30 * 86_400);
            }
            30..=44 => {
                // downloading with peers
                t.completed_bytes = size_bytes * rng.i64(0..95) / 100;
                started(&mut t);
                t.base_down = rng.i64(50_000..20_000_000);
                t.base_up = rng.i64(0..2_000_000);
            }
            45..=54 => {
                // stalled: started, incomplete, nobody to download from
                t.completed_bytes = size_bytes * rng.i64(0..80) / 100;
                started(&mut t);
            }
            55..=69 => {
                // paused (open but inactive)
                t.completed_bytes = size_bytes * rng.i64(0..100) / 100;
                started(&mut t);
                t.is_active = false;
            }
            70..=89 => {
                // stopped; half of them complete
                t.completed_bytes = if rng.bool() {
                    size_bytes
                } else {
                    size_bytes * rng.i64(0..100) / 100
                };
                t.custom.insert("rstorrent.queued".into(), "1".into());
            }
            90..=94 => {
                // errored
                t.completed_bytes = size_bytes * rng.i64(0..50) / 100;
                t.message = (*rng
                    .choice(
                        [
                            "Storage error: [File chunk write error: No space left on device]",
                            "Tracker: [Failure reason \"unregistered torrent\"]",
                            "Storage error: [Could not open file: Permission denied]",
                        ]
                        .iter(),
                    )
                    .unwrap())
                .to_owned();
                for tr in &mut t.trackers {
                    tr.failed = rng.i64(1..20);
                }
            }
            95..=97 => {
                // hash checking
                t.completed_bytes = size_bytes * rng.i64(0..100) / 100;
                started(&mut t);
                t.hashing_left = rng.f64() * 600.0 + 5.0;
            }
            _ => {
                // magnet still fetching metadata
                t.size_bytes = 0;
                t.completed_bytes = 0;
                t.files.clear();
                started(&mut t);
            }
        }
        t.down_total = t.completed_bytes;
        if t.is_active && !t.complete() {
            t.peers_complete = if t.base_down > 0 { rng.i64(1..60) } else { 0 };
            t.peers_accounted = t.peers_complete + rng.i64(0..30);
        } else if t.is_active {
            t.peers_accounted = if t.base_up > 0 { rng.i64(1..40) } else { 0 };
        }
        t
    }

    pub fn insert(&mut self, t: SimTorrent) -> bool {
        if self.index.contains_key(&t.hash) {
            return false;
        }
        self.index.insert(t.hash.clone(), self.torrents.len());
        self.torrents.push(t);
        true
    }

    pub fn remove(&mut self, hash: &str) -> bool {
        let Some(i) = self.index.remove(hash) else {
            return false;
        };
        self.torrents.swap_remove(i);
        if i < self.torrents.len() {
            self.index.insert(self.torrents[i].hash.clone(), i);
        }
        true
    }

    pub fn get(&self, hash: &str) -> Option<&SimTorrent> {
        self.index.get(hash).map(|&i| &self.torrents[i])
    }

    pub fn get_mut(&mut self, hash: &str) -> Option<&mut SimTorrent> {
        self.index.get(hash).map(|&i| &mut self.torrents[i])
    }

    /// Simulated wall-clock seconds (real time since start, offset to a fixed epoch).
    pub fn now(&self) -> i64 {
        if self.frozen {
            return self.epoch;
        }
        self.epoch + self.started.elapsed().as_secs() as i64
    }

    /// Advance rates and progress to the present. Cheap enough to call on every request.
    pub fn tick(&mut self) {
        if self.frozen {
            return;
        }
        let dt = self.last_tick.elapsed().as_secs_f64();
        if dt < 0.25 {
            return;
        }
        self.last_tick = Instant::now();
        self.advance(dt);
    }

    /// Moves the simulation `dt` seconds forward.
    fn advance(&mut self, dt: f64) {
        let now = self.now();
        let (mut sum_down, mut sum_up) = (0i64, 0i64);
        let rng = &mut self.rng;
        for t in &mut self.torrents {
            if t.hashing_left > 0.0 {
                t.hashing_left -= dt;
                t.down_rate = 0;
                t.up_rate = 0;
                continue;
            }
            if !(t.state == 1 && t.is_active) {
                t.down_rate = 0;
                t.up_rate = 0;
                continue;
            }
            let walk = |base: i64, rng: &mut fastrand::Rng| {
                if base == 0 {
                    0
                } else {
                    (base as f64 * (0.6 + 0.8 * rng.f64())) as i64
                }
            };
            if !t.complete() && t.size_bytes > 0 {
                t.down_rate = walk(t.base_down, rng);
                let got = ((t.down_rate as f64 * dt) as i64).min(t.size_bytes - t.completed_bytes);
                t.completed_bytes += got;
                t.down_total += got;
                if t.complete() {
                    t.timestamp_finished = now;
                    t.down_rate = 0;
                    t.peers_complete = 0;
                }
            } else {
                t.down_rate = 0;
            }
            t.up_rate = walk(t.base_up, rng);
            t.up_total += (t.up_rate as f64 * dt) as i64;
            sum_down += t.down_rate;
            sum_up += t.up_rate;
        }
        self.globals.down_total += (sum_down as f64 * dt) as i64;
        self.globals.up_total += (sum_up as f64 * dt) as i64;
        if self.globals.ratio_enabled && self.ratio_checked.elapsed() >= self.ratio_every {
            self.ratio_checked = Instant::now();
            self.on_ratio();
        }
    }

    /// rtorrent's `on_ratio=seeding` (src/command_events.cc, 0.15.7): every
    /// seeding download not ignoring commands that uploaded at least the
    /// threshold and reached the minimum ratio, or passed a nonzero maximum,
    /// gets the group's command, `d.try_close= ;d.ignore_commands.set=1`.
    pub fn on_ratio(&mut self) {
        let value = |name: &str| {
            self.globals
                .settings
                .get(name)
                .and_then(Value::as_i64)
                .unwrap_or(0)
        };
        let (min, max, upload) = (
            value("group2.seeding.ratio.min"),
            value("group2.seeding.ratio.max"),
            value("group2.seeding.ratio.upload"),
        );
        for t in &mut self.torrents {
            if !(t.state == 1 && t.is_active && t.complete()) || t.ignore_commands {
                continue;
            }
            let (done, up) = (t.completed_bytes, t.up_total);
            let reached = up >= upload && up * 100 >= done * min;
            if !reached && !(max > 0 && up * 100 > done * max) {
                continue;
            }
            t.state = 0;
            t.is_open = false;
            t.is_active = false;
            t.up_rate = 0;
            t.ignore_commands = true;
        }
    }

    pub fn global_rates(&self) -> (i64, i64) {
        self.torrents
            .iter()
            .fold((0, 0), |(d, u), t| (d + t.down_rate, u + t.up_rate))
    }

    pub(crate) fn rng(&mut self) -> &mut fastrand::Rng {
        &mut self.rng
    }
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
