//! Method dispatch for the mock: rtorrent's names, argument conventions and fault codes.

use rtorrent_rpc::{Value, xmlrpc};
use std::collections::HashSet;

use super::sim::{Sim, SimTorrent, SimTracker};
use crate::bencode;

/// An RPC fault. Codes and wording differ by protocol, exactly as in rtorrent 0.15.7.
#[derive(Debug, Clone, PartialEq)]
pub enum Fault {
    /// Unknown method (XML -506 "method 'x' not defined", JSON -32601 "method not found: x").
    NoMethod(String),
    /// Bad arguments or unknown target (XML -500, JSON -32602), "invalid parameters: …".
    Params(String),
    /// Anything else (XML -500, JSON -32000).
    Internal(String),
}

impl Fault {
    fn params(msg: impl Into<String>) -> Self {
        Fault::Params(format!("invalid parameters: {}", msg.into()))
    }

    fn no_method(name: &str) -> Self {
        Fault::NoMethod(name.to_owned())
    }

    fn no_hash() -> Self {
        Fault::params("info-hash not found")
    }

    pub fn injected() -> Self {
        Fault::Internal("injected fault".into())
    }

    /// `(faultCode, faultString)` as rtorrent's XML-RPC backend reports it.
    pub fn xml(&self) -> (i64, String) {
        match self {
            Fault::NoMethod(m) => (-506, format!("method '{m}' not defined")),
            Fault::Params(msg) | Fault::Internal(msg) => (-500, msg.clone()),
        }
    }

    /// `(code, message)` as rtorrent's JSON-RPC backend reports it.
    pub fn json(&self) -> (i64, String) {
        match self {
            Fault::NoMethod(m) => (-32601, format!("method not found: {m}")),
            Fault::Params(msg) => (-32602, msg.clone()),
            Fault::Internal(msg) => (-32000, msg.clone()),
        }
    }
}

type R = Result<Value, Fault>;

const D_GETTERS: &[&str] = &[
    "d.base_path",
    "d.bitfield",
    "d.chunk_size",
    "d.chunks_seen",
    "d.complete",
    "d.completed_bytes",
    "d.completed_chunks",
    "d.connection_current",
    "d.creation_date",
    "d.custom",
    "d.custom1",
    "d.custom2",
    "d.custom3",
    "d.custom4",
    "d.custom5",
    "d.directory",
    "d.directory_base",
    "d.down.rate",
    "d.down.total",
    "d.free_diskspace",
    "d.hash",
    "d.hashing",
    "d.is_active",
    "d.is_hash_checking",
    "d.is_multi_file",
    "d.is_open",
    "d.is_private",
    "d.left_bytes",
    "d.load_date",
    "d.message",
    "d.name",
    "d.peers_accounted",
    "d.peers_complete",
    "d.peers_connected",
    "d.peers_max",
    "d.peers_not_connected",
    "d.ignore_commands",
    "d.priority",
    "d.ratio",
    "d.size_bytes",
    "d.size_chunks",
    "d.size_files",
    "d.skip.total",
    "d.state",
    "d.throttle_name",
    "d.timestamp.finished",
    "d.timestamp.started",
    "d.tracker_size",
    "d.up.rate",
    "d.up.total",
];
const D_ACTIONS: &[&str] = &[
    "d.check_hash",
    "d.close",
    "d.custom.set",
    "d.custom1.set",
    "d.custom2.set",
    "d.custom3.set",
    "d.custom4.set",
    "d.custom5.set",
    "d.directory.set",
    "d.directory_base.set",
    "d.erase",
    "d.ignore_commands.set",
    "d.open",
    "d.pause",
    "d.priority.set",
    "d.resume",
    "d.start",
    "d.stop",
    "d.throttle_name.set",
    "d.tracker.insert",
    "d.tracker_announce",
    "d.update_priorities",
];
const T_GETTERS: &[&str] = &[
    "t.activity_time_last",
    "t.activity_time_next",
    "t.failed_counter",
    "t.group",
    "t.is_busy",
    "t.is_enabled",
    "t.latest_event",
    "t.normal_interval",
    "t.scrape_complete",
    "t.scrape_downloaded",
    "t.scrape_incomplete",
    "t.success_counter",
    "t.type",
    "t.url",
];
const F_GETTERS: &[&str] = &[
    "f.completed_chunks",
    "f.frozen_path",
    "f.path",
    "f.priority",
    "f.size_bytes",
    "f.size_chunks",
];
const P_GETTERS: &[&str] = &[
    "p.address",
    "p.client_version",
    "p.completed_percent",
    "p.down_rate",
    "p.down_total",
    "p.id",
    "p.is_encrypted",
    "p.is_incoming",
    "p.is_obfuscated",
    "p.is_preferred",
    "p.is_snubbed",
    "p.is_unwanted",
    "p.peer_rate",
    "p.port",
    "p.up_rate",
    "p.up_total",
];
const GLOBALS: &[&str] = &[
    "d.multicall2",
    "dht.statistics",
    "f.multicall",
    "f.priority.set",
    "load.normal",
    "p.banned.set",
    "p.disconnect",
    "load.raw",
    "load.raw_start",
    "load.raw_start_verbose",
    "load.raw_verbose",
    "load.start",
    "load.start_verbose",
    "load.verbose",
    "network.listen.port",
    "network.port_range",
    "network.port_range.set",
    "network.port_random",
    "network.port_random.set",
    "dht.mode.set",
    "directory.default",
    "directory.default.set",
    "protocol.encryption.set",
    "protocol.pex.set",
    "throttle.down",
    "throttle.down.max",
    "throttle.max_downloads.global",
    "throttle.max_downloads.global.set",
    "throttle.max_peers.normal",
    "throttle.max_peers.normal.set",
    "throttle.max_peers.seed",
    "throttle.max_peers.seed.set",
    "throttle.max_uploads",
    "throttle.max_uploads.set",
    "throttle.max_uploads.global",
    "throttle.max_uploads.global.set",
    "throttle.up",
    "throttle.up.max",
    "p.multicall",
    "protocol.pex",
    "system.api_version",
    "system.client_version",
    "system.hostname",
    "system.library_version",
    "system.listMethods",
    "system.multicall",
    "system.pid",
    "system.time",
    "system.time_seconds",
    "t.is_enabled.set",
    "t.multicall",
    "throttle.global_down.max_rate",
    "throttle.global_down.max_rate.set",
    "throttle.global_down.rate",
    "throttle.global_down.total",
    "throttle.global_up.max_rate",
    "throttle.global_up.max_rate.set",
    "throttle.global_up.rate",
    "throttle.global_up.total",
    "execute.nothrow",
    "execute.throw",
    "group.seeding.ratio.command",
    "group.seeding.ratio.disable",
    "group.seeding.ratio.enable",
    "group2.seeding.ratio.max",
    "group2.seeding.ratio.max.set",
    "group2.seeding.ratio.min",
    "group2.seeding.ratio.min.set",
    "group2.seeding.ratio.upload",
    "group2.seeding.ratio.upload.set",
    "group2.seeding.view",
    "method.has_key",
    "mock.incoming.set",
    "method.insert",
    "method.set_key",
    "view.add",
    "view.filter",
    "view.filter_all",
    "view.list",
    "view.size",
];
const VIEWS: &[&str] = &[
    "main",
    "default",
    "name",
    "active",
    "started",
    "stopped",
    "complete",
    "incomplete",
    "hashing",
    "seeding",
    "leeching",
];

impl Sim {
    /// Handle one call. `system.multicall` recurses into this.
    pub fn call(&mut self, method: &str, params: &[Value]) -> R {
        self.tick();
        match method {
            "system.multicall" => self.system_multicall(params),
            "system.listMethods" => Ok(Value::Array(
                [
                    GLOBALS, D_GETTERS, D_ACTIONS, T_GETTERS, F_GETTERS, P_GETTERS,
                ]
                .concat()
                .into_iter()
                .map(Value::from)
                .collect(),
            )),
            "system.client_version" | "system.library_version" => Ok(self.version.clone().into()),
            "system.api_version" => Ok(Value::Int(11)),
            "system.hostname" => Ok("rstorrent-mock".into()),
            "system.pid" => Ok(Value::Int(std::process::id().into())),
            "system.time" | "system.time_seconds" => Ok(Value::Int(self.now())),
            "view.list" => Ok(Value::Array(
                VIEWS.iter().map(|v| Value::from(*v)).collect(),
            )),
            "view.size" => {
                let view = params.get(1).and_then(Value::as_str).unwrap_or("main");
                if let Some((_, members)) = self.views.get(view) {
                    return Ok(Value::Int(members.len() as i64));
                }
                if !VIEWS.contains(&view) {
                    return Err(Fault::params(format!("could not find view: {view}")));
                }
                Ok(Value::Int(
                    self.torrents.iter().filter(|t| in_view(t, view)).count() as i64,
                ))
            }
            "execute.throw" | "execute.nothrow" => {
                let args: Vec<String> = params.iter().skip(1).map(value_to_arg).collect();
                // Paths under a `/denied` directory fail, like a permission error would.
                let denied = args.iter().skip(1).any(|a| a.contains("/denied"));
                self.executed.push(args);
                if denied && method == "execute.throw" {
                    return Err(Fault::Internal("Bad return code.".into()));
                }
                Ok(Value::Int(0))
            }
            "view.add" => {
                let name = params
                    .get(1)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                if VIEWS.contains(&name.as_str()) || self.views.contains_key(&name) {
                    return Err(Fault::Internal(format!("view \"{name}\" already exists")));
                }
                // Like rtorrent, a new view starts with every download in it.
                let all = self.torrents.iter().map(|t| t.hash.clone()).collect();
                self.views.insert(name, (String::new(), all));
                Ok(Value::Int(0))
            }
            "view.filter" => {
                let name = params.get(1).and_then(Value::as_str).unwrap_or_default();
                let expr = params
                    .get(2)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let v = self
                    .views
                    .get_mut(name)
                    .ok_or_else(|| Fault::params(format!("could not find view: {name}")))?;
                v.0 = expr;
                Ok(Value::Int(0))
            }
            "view.filter_all" => {
                let name = params
                    .get(1)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let expr = self
                    .views
                    .get(&name)
                    .map(|v| v.0.clone())
                    .ok_or_else(|| Fault::params(format!("could not find view: {name}")))?;
                let mut members = Vec::new();
                for t in &self.torrents {
                    if eval_filter(t, &expr)? {
                        members.push(t.hash.clone());
                    }
                }
                self.views.get_mut(&name).unwrap().1 = members;
                Ok(Value::Int(0))
            }
            "network.listen.port" => Ok(Value::Int(self.globals.listen_port)),
            "group.seeding.ratio.enable" | "group.seeding.ratio.disable" => {
                self.globals.ratio_enabled = method.ends_with("enable");
                Ok(Value::Int(0))
            }
            "group.seeding.ratio.command" => Err(Fault::params("Target of wrong type to command.")),
            "group2.seeding.view" => Ok("seeding".into()),
            "mock.incoming.set" => {
                // Mock-only: force peers' p.is_incoming (1 or 0), or -1 for the random mix.
                self.globals.incoming = match params.get(1).and_then(Value::as_i64) {
                    Some(1) => Some(true),
                    Some(0) => Some(false),
                    _ => None,
                };
                Ok(Value::Int(0))
            }
            "method.set_key" => {
                // (target, event, key, [command]); no command removes the key.
                let arg = |i: usize| {
                    params
                        .get(i)
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned()
                };
                let (event, key) = (arg(1), arg(2));
                if event.is_empty() || key.is_empty() {
                    return Err(Fault::params("Invalid key."));
                }
                match params.get(3) {
                    Some(command) => {
                        self.globals
                            .handlers
                            .insert((event, key), value_to_arg(command));
                    }
                    None => {
                        self.globals.handlers.remove(&(event, key));
                    }
                }
                Ok(Value::Int(0))
            }
            "method.has_key" => {
                let arg = |i: usize| {
                    params
                        .get(i)
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned()
                };
                Ok(Value::Int(
                    self.globals.handlers.contains_key(&(arg(1), arg(2))) as i64,
                ))
            }
            "method.insert" => {
                // (target, name, type, [initial value]); only plain variables are modelled.
                let name = params
                    .get(1)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let kind = params.get(2).and_then(Value::as_str).unwrap_or_default();
                let known = GLOBALS.contains(&name.as_str())
                    || D_GETTERS.contains(&name.as_str())
                    || D_ACTIONS.contains(&name.as_str());
                if name.is_empty()
                    || known
                    || self.globals.variables.contains_key(&name)
                    || self.globals.methods.contains_key(&name)
                {
                    return Err(Fault::Params("Invalid key.".into()));
                }
                if kind == "simple" {
                    let body = params.get(3).and_then(Value::as_str).unwrap_or_default();
                    self.globals.methods.insert(name, body.to_owned());
                    return Ok(Value::Int(0));
                }
                let initial = match kind {
                    "value" => Value::Int(params.get(3).and_then(Value::as_i64).unwrap_or(0)),
                    "string" => params
                        .get(3)
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .into(),
                    _ => return Err(Fault::params("unsupported method type in the mock")),
                };
                self.globals.variables.insert(name, initial);
                Ok(Value::Int(0))
            }
            "rstorrent.queue.claim" if self.globals.methods.contains_key(method) => {
                // Model the single daemon-side compare and grant used by both engines.
                let owner = params.get(1).and_then(Value::as_str).unwrap_or_default();
                let until = params.get(2).and_then(Value::as_i64).unwrap_or(0);
                let previous = self.globals.variables.get("rstorrent.queue.owner");
                let expires = self.globals.variables.get("rstorrent.queue.until");
                if previous.and_then(Value::as_str) == Some(owner)
                    || expires.and_then(Value::as_i64).unwrap_or(0) < self.now()
                {
                    self.globals
                        .variables
                        .insert("rstorrent.queue.owner".into(), owner.into());
                    self.globals
                        .variables
                        .insert("rstorrent.queue.until".into(), Value::Int(until));
                    Ok(Value::Int(until))
                } else {
                    Ok(Value::Int(0))
                }
            }
            m if self.globals.variables.contains_key(m) => Ok(self.globals.variables[m].clone()),
            m if m.ends_with(".set") && self.globals.variables.contains_key(&m[..m.len() - 4]) => {
                let v = params
                    .get(1)
                    .cloned()
                    .ok_or_else(|| Fault::params("missing value"))?;
                let v = match (&self.globals.variables[&m[..m.len() - 4]], v) {
                    (Value::Int(_), Value::String(text)) => Value::Int(
                        text.trim()
                            .parse()
                            .map_err(|_| Fault::params("Not a value."))?,
                    ),
                    (_, v) => v,
                };
                self.globals
                    .variables
                    .insert(m[..m.len() - 4].to_owned(), v.clone());
                Ok(v)
            }
            m if self.globals.settings.contains_key(m) => Ok(self.globals.settings[m].clone()),
            m if m.ends_with(".set") && self.globals.settings.contains_key(&m[..m.len() - 4]) => {
                let key = *self
                    .globals
                    .settings
                    .keys()
                    .find(|k| **k == &m[..m.len() - 4])
                    .unwrap();
                let v = params
                    .get(1)
                    .cloned()
                    .ok_or_else(|| Fault::params("missing value"))?;
                // rtorrent echoes string settings and returns 0 for numbers.
                let reply = if matches!(v, Value::String(_)) {
                    v.clone()
                } else {
                    Value::Int(0)
                };
                self.globals.settings.insert(key, v);
                Ok(reply)
            }
            "dht.mode.set" => {
                let mode = params.get(1).and_then(Value::as_str).unwrap_or_default();
                if !["on", "off", "auto", "disable"].contains(&mode) {
                    return Err(Fault::params("Could not find a matching DHT mode"));
                }
                self.globals.dht_mode = mode.to_owned();
                Ok(Value::Int(0))
            }
            "protocol.encryption.set" => {
                let opts: Vec<String> = params
                    .iter()
                    .skip(1)
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect();
                const KNOWN: &[&str] = &[
                    "none",
                    "allow_incoming",
                    "try_outgoing",
                    "require",
                    "require_RC4",
                    "enable_retry",
                    "prefer_plaintext",
                ];
                if opts.is_empty() || opts.iter().any(|o| !KNOWN.contains(&o.as_str())) {
                    return Err(Fault::params("Invalid option name."));
                }
                self.globals.encryption = opts;
                Ok(Value::Int(0))
            }
            "throttle.down" | "throttle.up" => {
                // (target, name, value): rtorrent wants the KiB/s value as a string.
                let name = params
                    .get(1)
                    .and_then(Value::as_str)
                    .ok_or_else(|| Fault::params("Wrong object type."))?
                    .to_owned();
                let kib: i64 = match params.get(2) {
                    Some(Value::String(s)) => s
                        .trim()
                        .parse()
                        .map_err(|_| Fault::params("Wrong object type."))?,
                    _ => return Err(Fault::params("Wrong object type.")),
                };
                let entry = self.globals.throttles.entry(name).or_insert((0, 0));
                if method == "throttle.down" {
                    entry.0 = kib
                } else {
                    entry.1 = kib
                }
                Ok(Value::Int(0))
            }
            "throttle.down.max" | "throttle.up.max" => {
                let name = params.get(1).and_then(Value::as_str).unwrap_or_default();
                let down = method == "throttle.down.max";
                Ok(Value::Int(match self.globals.throttles.get(name) {
                    None => -1,
                    // Named groups are inactive while the matching global cap is unlimited.
                    Some(_)
                        if (if down {
                            self.globals.down_max
                        } else {
                            self.globals.up_max
                        }) == 0 =>
                    {
                        0
                    }
                    Some((d, u)) => 1024 * if down { *d } else { *u },
                }))
            }
            "dht.statistics" => Ok(Value::Struct(vec![
                ("dht".into(), self.globals.dht_mode.clone().into()),
                ("active".into(), Value::Int(1)),
                ("nodes".into(), Value::Int(self.globals.dht_nodes)),
                ("buckets".into(), Value::Int(24)),
                ("peers".into(), Value::Int(self.globals.dht_nodes * 3)),
            ])),
            "throttle.global_down.rate" => Ok(Value::Int(self.global_rates().0)),
            "throttle.global_up.rate" => Ok(Value::Int(self.global_rates().1)),
            "throttle.global_down.total" => Ok(Value::Int(self.globals.down_total)),
            "throttle.global_up.total" => Ok(Value::Int(self.globals.up_total)),
            "throttle.global_down.max_rate" => Ok(Value::Int(self.globals.down_max)),
            "throttle.global_up.max_rate" => Ok(Value::Int(self.globals.up_max)),
            "throttle.global_down.max_rate.set" => {
                self.globals.down_max = int_arg(params, 1)?;
                Ok(Value::Int(0))
            }
            "throttle.global_up.max_rate.set" => {
                self.globals.up_max = int_arg(params, 1)?;
                Ok(Value::Int(0))
            }
            "d.multicall2" => self.d_multicall(params),
            "t.multicall" | "f.multicall" | "p.multicall" => self.sub_multicall(method, params),
            m if m.starts_with("load.") && GLOBALS.contains(&m) => self.load(m, params),
            "f.priority.set" | "t.is_enabled.set" => self.sub_set(method, params),
            "p.banned.set" | "p.disconnect" => {
                let target = target(params)?.to_owned();
                if !target.contains(":p") {
                    return Err(Fault::params("expected HASH:pID target"));
                }
                self.dropped_peers.push(target);
                Ok(Value::Int(0))
            }
            m if m.starts_with("d.") && (D_GETTERS.contains(&m) || D_ACTIONS.contains(&m)) => {
                let hash = target(params)?;
                let args: Vec<String> = params.iter().skip(1).map(value_to_arg).collect();
                if D_ACTIONS.contains(&m) {
                    self.d_action(&hash, m, &args)
                } else {
                    let t = self.get(&hash).ok_or_else(Fault::no_hash)?;
                    d_get(t, m, &args)
                }
            }
            other => Err(Fault::no_method(other)),
        }
    }

    fn system_multicall(&mut self, params: &[Value]) -> R {
        let calls = params
            .first()
            .and_then(Value::as_array)
            .ok_or_else(|| Fault::params("system.multicall expects an array"))?;
        let mut out = Vec::with_capacity(calls.len());
        for c in calls {
            let method = c
                .get("methodName")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let sub_params = c
                .get("params")
                .and_then(Value::as_array)
                .unwrap_or_default();
            out.push(match self.call(method, sub_params) {
                Ok(v) => Value::Array(vec![v]),
                Err(f) => {
                    let (code, msg) = f.xml();
                    xmlrpc::fault_struct(code, &msg)
                }
            });
        }
        Ok(Value::Array(out))
    }

    fn d_multicall(&mut self, params: &[Value]) -> R {
        // params: target (""), view, then "d.cmd=" strings.
        let view = params.get(1).and_then(Value::as_str).unwrap_or("main");
        let view = if view.is_empty() { "main" } else { view };
        let custom: Option<HashSet<String>> = self
            .views
            .get(view)
            .map(|(_, m)| m.iter().cloned().collect());
        if custom.is_none() && !VIEWS.contains(&view) {
            return Err(Fault::params(format!("could not find view: {view}")));
        }
        let cmds: Vec<(String, Vec<String>)> = params.iter().skip(2).map(parse_d_cmd).collect();
        let now = self.now();
        let mut rows = Vec::new();
        let member = |t: &SimTorrent| match &custom {
            Some(m) => m.contains(&t.hash),
            None => in_view(t, view),
        };
        for t in self.torrents.iter().filter(|t| member(t)) {
            let mut row = Vec::with_capacity(cmds.len());
            for (name, args) in &cmds {
                row.push(if name == "cat" {
                    eval_cat(t, &args[0], now)?
                } else {
                    d_get(t, name, args)?
                });
            }
            rows.push(Value::Array(row));
        }
        Ok(Value::Array(rows))
    }

    fn sub_multicall(&mut self, method: &str, params: &[Value]) -> R {
        // params: hash, "" (pattern), then "x.cmd=" strings.
        let hash = target(params)?;
        let cmds: Vec<(String, Vec<String>)> = params.iter().skip(2).map(parse_cmd).collect();
        let now = self.now();
        let t = self.get(&hash).ok_or_else(Fault::no_hash)?;
        let rows: Vec<Vec<Value>> = match method {
            "t.multicall" => t
                .trackers
                .iter()
                .map(|tr| {
                    cmds.iter()
                        .map(|(c, _)| t_get(tr, c, now))
                        .collect::<Result<_, _>>()
                })
                .collect::<Result<_, _>>()?,
            "f.multicall" => t
                .files
                .iter()
                .enumerate()
                .map(|(i, _)| {
                    cmds.iter()
                        .map(|(c, _)| f_get(t, i, c))
                        .collect::<Result<_, _>>()
                })
                .collect::<Result<_, _>>()?,
            _ => {
                let gone = |p: &SimPeer| {
                    let id = format!("{}:p{}:{}", t.hash, p.address, p.port);
                    self.dropped_peers.contains(&id)
                };
                let forced = self.globals.incoming;
                let peers: Vec<SimPeer> = sim_peers(t)
                    .into_iter()
                    .filter(|p| !gone(p))
                    .map(|mut p| {
                        if let Some(incoming) = forced {
                            p.incoming = incoming;
                        }
                        p
                    })
                    .collect();
                peers
                    .iter()
                    .map(|p| {
                        cmds.iter()
                            .map(|(c, _)| p_get(p, c))
                            .collect::<Result<_, _>>()
                    })
                    .collect::<Result<_, _>>()?
            }
        };
        Ok(Value::Array(rows.into_iter().map(Value::Array).collect()))
    }

    fn sub_set(&mut self, method: &str, params: &[Value]) -> R {
        // target "HASH:f3" / "HASH:t0", value
        let target = target(params)?;
        let (hash, sub) = target
            .split_once(':')
            .ok_or_else(|| Fault::params("expected HASH:xN target"))?;
        let index: usize = sub[1..]
            .parse()
            .map_err(|_| Fault::params("bad sub-target index"))?;
        let value = int_arg(params, 1)?;
        let t = self.get_mut(hash).ok_or_else(Fault::no_hash)?;
        match method {
            "f.priority.set" => {
                t.files
                    .get_mut(index)
                    .ok_or_else(|| Fault::params("no such file"))?
                    .priority = value
            }
            _ => {
                t.trackers
                    .get_mut(index)
                    .ok_or_else(|| Fault::params("no such tracker"))?
                    .enabled = value != 0
            }
        }
        Ok(Value::Int(0))
    }

    fn load(&mut self, method: &str, params: &[Value]) -> R {
        // params: target (""), data (base64 for raw, path/URI otherwise), then "d.cmd=..." strings.
        let start = method.contains("start");
        let raw = method.starts_with("load.raw");
        let now = self.now();
        let mut t = if raw {
            let data = match params.get(1) {
                Some(Value::Base64(b)) => b.clone(),
                Some(Value::String(s)) => s.as_bytes().to_vec(),
                _ => return Err(Fault::params("load.raw expects torrent data")),
            };
            torrent_from_bytes(&data, now)
                .ok_or_else(|| Fault::params("could not parse torrent data"))?
        } else {
            let uri = params.get(1).and_then(Value::as_str).unwrap_or_default();
            // Like rtorrent 0.15.7: with DHT off, a magnet without a tracker isn't
            // created ("Could not find any trackers"), yet the load still answers 0.
            if self.globals.dht_mode == "disable" && !uri.contains("tr=") {
                return Ok(Value::Int(0));
            }
            magnet_torrent(uri, now).ok_or_else(|| Fault::params("mock only loads magnet: URIs"))?
        };
        // Fast resume data (libtorrent_resume, as "skip hash check" adds) marks the
        // data complete, as rtorrent takes it on trust.
        if raw {
            let bytes: &[u8] = match params.get(1) {
                Some(Value::Base64(b)) => b,
                Some(Value::String(s)) => s.as_bytes(),
                _ => &[],
            };
            if bytes.windows(20).any(|w| w == b"17:libtorrent_resume") {
                t.completed_bytes = t.size_bytes;
                t.timestamp_finished = now;
            }
        }
        let hash = t.hash.clone();
        if self.get(&hash).is_some() {
            // rtorrent silently ignores duplicates in non-verbose loads.
            return Ok(Value::Int(0));
        }
        t.load_date = now;
        if start {
            t.state = 1;
            t.is_open = true;
            t.is_active = true;
            t.timestamp_started = now;
        }
        self.insert(t);
        for p in params.iter().skip(2) {
            let (name, args) = parse_cmd(p);
            self.d_action(&hash, &name, &args)?;
        }
        Ok(Value::Int(0))
    }

    fn d_action(&mut self, hash: &str, m: &str, args: &[String]) -> R {
        if m == "d.erase" {
            return if self.remove(hash) {
                Ok(Value::Int(0))
            } else {
                Err(Fault::no_hash())
            };
        }
        let now = self.now();
        let peers_hint = self.rng().i64(0..40);
        let t = self.get_mut(hash).ok_or_else(Fault::no_hash)?;
        let arg = |i: usize| args.get(i).cloned().unwrap_or_default();
        match m {
            "d.start" => {
                t.state = 1;
                t.is_open = true;
                t.is_active = true;
                t.timestamp_started = now;
                t.message.clear();
                if t.peers_accounted == 0 {
                    t.peers_accounted = peers_hint;
                }
            }
            "d.stop" => {
                t.state = 0;
                t.is_active = false;
            }
            "d.pause" => t.is_active = false,
            "d.resume" if t.state == 1 => t.is_active = true,
            "d.resume" => {}
            "d.open" => t.is_open = true,
            "d.close" => {
                t.is_open = false;
                t.is_active = false;
            }
            "d.check_hash" => t.hashing_left = 2.0,
            "d.custom.set" => {
                t.custom.insert(arg(0), arg(1));
            }
            "d.custom1.set" => t.custom1 = arg(0),
            "d.custom2.set" | "d.custom3.set" | "d.custom4.set" | "d.custom5.set" => {
                t.custom.insert(m[2..9].to_owned(), arg(0));
            }
            // `d.directory.set` appends the name for multi-file torrents; `_base` doesn't.
            "d.directory.set" if t.files.len() > 1 => {
                t.directory = format!("{}/{}", arg(0).trim_end_matches('/'), t.name)
            }
            "d.directory.set" | "d.directory_base.set" => t.directory = arg(0),
            "d.priority.set" => t.priority = arg(0).parse().unwrap_or(2),
            "d.ignore_commands.set" => t.ignore_commands = arg(0).trim() != "0",
            "d.throttle_name.set" if t.is_active => {
                return Err(Fault::params("Cannot set throttle on active download."));
            }
            "d.throttle_name.set" => t.throttle_name = arg(0),
            "d.tracker.insert" => {
                let group = arg(0).parse().unwrap_or(0);
                t.trackers.push(SimTracker {
                    url: arg(1),
                    group,
                    enabled: true,
                    scrape_complete: 0,
                    scrape_incomplete: 0,
                    failed: 0,
                    success: 0,
                    next_announce: now + 60,
                });
            }
            "d.tracker_announce" | "d.update_priorities" => {}
            other => return Err(Fault::no_method(other)),
        }
        Ok(Value::Int(0))
    }
}

fn in_view(t: &SimTorrent, view: &str) -> bool {
    match view {
        "started" => t.state == 1,
        "stopped" => t.state == 0,
        "complete" => t.complete(),
        "incomplete" => !t.complete(),
        "hashing" => t.is_hashing(),
        "seeding" => t.state == 1 && t.complete(),
        "leeching" => t.state == 1 && !t.complete(),
        // rtorrent adds a download to `active` when it resumes and only the ncurses UI ever
        // removes it, so it holds every started download that isn't sitting paused (verified
        // against 0.15.7: includes started downloads that failed to open).
        "active" => t.state == 1 && (t.is_active || !t.is_open),
        _ => true,
    }
}

fn d_get(t: &SimTorrent, m: &str, args: &[String]) -> R {
    let b = |v: bool| Value::Int(v as i64);
    Ok(match m {
        "d.hash" => t.hash.clone().into(),
        "d.name" => t.name.clone().into(),
        "d.base_path" if t.is_open && t.files.len() > 1 => t.directory.clone().into(),
        "d.base_path" if t.is_open => format!("{}/{}", t.directory, t.name).into(),
        "d.base_path" => "".into(),
        "d.directory" | "d.directory_base" => t.directory.clone().into(),
        "d.size_bytes" => Value::Int(t.size_bytes),
        "d.completed_bytes" => Value::Int(t.completed_bytes),
        "d.left_bytes" => Value::Int(t.size_bytes - t.completed_bytes),
        "d.chunk_size" => Value::Int(t.chunk_size),
        "d.size_chunks" => Value::Int(t.size_chunks()),
        "d.completed_chunks" => Value::Int(t.completed_chunks()),
        "d.size_files" => Value::Int(t.files.len() as i64),
        "d.skip.total" => Value::Int(t.size_bytes / 5000),
        "d.peers_max" => Value::Int(if t.complete() { 100 } else { 200 }),
        "d.is_multi_file" => b(t.files.len() > 1),
        "d.state" => Value::Int(t.state),
        "d.is_open" => b(t.is_open),
        "d.is_active" => b(t.is_active),
        "d.complete" => b(t.complete()),
        "d.is_hash_checking" => b(t.is_hashing()),
        "d.hashing" => Value::Int(if t.is_hashing() { 1 } else { 0 }),
        "d.is_private" => Value::Int(0),
        "d.down.rate" => Value::Int(t.down_rate),
        "d.up.rate" => Value::Int(t.up_rate),
        "d.down.total" => Value::Int(t.down_total),
        "d.up.total" => Value::Int(t.up_total),
        "d.ratio" => Value::Int(t.ratio_permille()),
        "d.peers_complete" => Value::Int(t.peers_complete),
        "d.peers_accounted" | "d.peers_connected" => Value::Int(t.peers_accounted),
        "d.peers_not_connected" => Value::Int(t.peers_accounted * 2),
        "d.message" => t.message.clone().into(),
        "d.custom1" => t.custom1.clone().into(),
        "d.custom2" | "d.custom3" | "d.custom4" | "d.custom5" => {
            t.custom.get(&m[2..9]).cloned().unwrap_or_default().into()
        }
        "d.custom" => t
            .custom
            .get(args.first().map(String::as_str).unwrap_or(""))
            .cloned()
            .unwrap_or_default()
            .into(),
        "d.load_date" => Value::Int(t.load_date),
        "d.creation_date" => Value::Int(t.creation_date),
        "d.priority" => Value::Int(t.priority),
        "d.ignore_commands" => b(t.ignore_commands),
        "d.throttle_name" => t.throttle_name.clone().into(),
        "d.timestamp.started" => Value::Int(t.timestamp_started),
        "d.timestamp.finished" => Value::Int(t.timestamp_finished),
        "d.tracker_size" => Value::Int(t.trackers.len() as i64),
        "d.connection_current" => if t.complete() { "seed" } else { "leech" }.into(),
        "d.free_diskspace" => Value::Int(4_200_000_000_000),
        "d.bitfield" => bitfield_hex(t).into(),
        "d.chunks_seen" => chunks_seen_hex(t).into(),
        other => return Err(Fault::no_method(other)),
    })
}

fn t_get(tr: &SimTracker, m: &str, now: i64) -> R {
    Ok(match m {
        "t.url" => tr.url.clone().into(),
        "t.group" => Value::Int(tr.group),
        "t.is_enabled" => Value::Int(tr.enabled as i64),
        "t.is_busy" => Value::Int(0),
        "t.scrape_complete" => Value::Int(tr.scrape_complete),
        "t.scrape_incomplete" => Value::Int(tr.scrape_incomplete),
        "t.scrape_downloaded" => Value::Int(tr.scrape_complete * 3),
        "t.activity_time_next" => Value::Int(tr.next_announce),
        "t.activity_time_last" => Value::Int(now - 600),
        "t.failed_counter" => Value::Int(tr.failed),
        "t.success_counter" => Value::Int(tr.success),
        "t.latest_event" => Value::Int(0),
        "t.normal_interval" => Value::Int(1800),
        "t.type" => Value::Int(if tr.url.starts_with("udp") { 2 } else { 1 }),
        other => return Err(Fault::no_method(other)),
    })
}

fn f_get(t: &SimTorrent, i: usize, m: &str) -> R {
    let f = &t.files[i];
    let chunks = (f.size_bytes + t.chunk_size - 1) / t.chunk_size.max(1);
    let done = if t.size_bytes == 0 {
        0
    } else {
        chunks * t.completed_bytes / t.size_bytes
    };
    Ok(match m {
        "f.path" => f.path.clone().into(),
        "f.frozen_path" => format!("{}/{}", t.directory, f.path).into(),
        "f.size_bytes" => Value::Int(f.size_bytes),
        "f.size_chunks" => Value::Int(chunks),
        "f.completed_chunks" => Value::Int(done),
        "f.priority" => Value::Int(f.priority),
        other => return Err(Fault::no_method(other)),
    })
}

struct SimPeer {
    address: String,
    port: i64,
    client: &'static str,
    percent: i64,
    down: i64,
    up: i64,
    encrypted: bool,
    incoming: bool,
}

fn sim_peers(t: &SimTorrent) -> Vec<SimPeer> {
    if !t.is_active {
        return Vec::new();
    }
    let seed = u64::from_str_radix(&t.hash[..16], 16).unwrap_or(0);
    let mut rng = fastrand::Rng::with_seed(seed);
    let n = t.peers_accounted.max(0) as usize;
    (0..n)
        .map(|k| SimPeer {
            address: if k % 2 == 0 {
                format!("203.0.113.{}", rng.u8(1..255))
            } else {
                format!("198.51.100.{}", rng.u8(1..255))
            },
            port: rng.i64(10_000..65_000),
            client: rng
                .choice(
                    [
                        "qBittorrent 5.1.2",
                        "Transmission 4.1.0",
                        "Deluge 2.2.0",
                        "libtorrent/2.0.11",
                        "rTorrent 0.15.7",
                    ]
                    .iter(),
                )
                .unwrap(),
            percent: rng.i64(0..101),
            down: t.down_rate / n.max(1) as i64,
            up: t.up_rate / n.max(1) as i64,
            encrypted: rng.bool(),
            incoming: rng.bool(),
        })
        .collect()
}

fn p_get(p: &SimPeer, m: &str) -> R {
    Ok(match m {
        "p.address" => p.address.clone().into(),
        "p.port" => Value::Int(p.port),
        "p.id" => format!("{}:{}", p.address, p.port).into(),
        "p.client_version" => p.client.into(),
        "p.completed_percent" => Value::Int(p.percent),
        "p.down_rate" => Value::Int(p.down),
        "p.up_rate" => Value::Int(p.up),
        "p.down_total" => Value::Int(p.down * 600),
        "p.up_total" => Value::Int(p.up * 600),
        "p.is_encrypted" => Value::Int(p.encrypted as i64),
        "p.is_incoming" => Value::Int(p.incoming as i64),
        "p.is_snubbed" => Value::Int((p.port % 11 == 0) as i64),
        "p.is_obfuscated" => Value::Int(p.encrypted as i64),
        "p.is_preferred" => Value::Int(0),
        "p.is_unwanted" => Value::Int(0),
        "p.peer_rate" => Value::Int(p.down * 3 + 1024 * (p.percent + 1)),
        other => return Err(Fault::no_method(other)),
    })
}

/// `d.bitfield`: upper-case hex, MSB first; the first `completed_chunks` chunks are set.
fn bitfield_hex(t: &SimTorrent) -> String {
    let chunks = t.size_chunks() as usize;
    let done = t.completed_chunks() as usize;
    let mut bytes = vec![0u8; chunks.div_ceil(8)];
    // Scattered like a real swarm download, roughly `done` chunks in all.
    let per_mille = (done * 1000).checked_div(chunks).unwrap_or(0) as u64;
    for i in 0..chunks {
        let r = ((i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 40) % 1000;
        if done >= chunks || r < per_mille {
            bytes[i / 8] |= 0x80 >> (i % 8);
        }
    }
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

/// `d.chunks_seen`: two hex digits per chunk, the number of peers that have it.
fn chunks_seen_hex(t: &SimTorrent) -> String {
    let chunks = t.size_chunks() as usize;
    let seen = t.peers_accounted.clamp(0, 255) as usize;
    (0..chunks)
        .map(|i| format!("{:02X}", (seen + i % 3).min(255)))
        .collect()
}

fn target(params: &[Value]) -> Result<String, Fault> {
    params
        .first()
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| Fault::params("target must be a string"))
}

fn int_arg(params: &[Value], i: usize) -> Result<i64, Fault> {
    match params.get(i) {
        Some(Value::Int(v)) => Ok(*v),
        Some(Value::String(s)) => s
            .parse()
            .map_err(|_| Fault::params(format!("expected integer, got {s:?}"))),
        _ => Err(Fault::params("missing integer argument")),
    }
}

fn value_to_arg(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Int(i) => i.to_string(),
        Value::Bool(b) => (*b as u8).to_string(),
        other => format!("{other:?}"),
    }
}

/// Evaluate a view filter in RPC (`cmd=`) syntax: `d.field=` (truthy) or
/// `or={d.a=,d.b=}` / `and={…}`. The rc-file `((cmd))` form is false for every download,
/// exactly as rtorrent 0.15.7 behaves over RPC (spike S2).
fn eval_filter(t: &SimTorrent, expr: &str) -> Result<bool, Fault> {
    let truthy = |cmd: &str| -> Result<bool, Fault> {
        let (name, args) = parse_cmd(&Value::from(cmd));
        Ok(match d_get(t, &name, &args)? {
            Value::Int(i) => i != 0,
            Value::String(s) => !s.is_empty(),
            _ => false,
        })
    };
    let expr = expr.trim();
    if expr.is_empty() || expr.starts_with("((") {
        return Ok(expr.is_empty());
    }
    for (op, any) in [("or={", true), ("and={", false)] {
        if let Some(inner) = expr.strip_prefix(op).and_then(|r| r.strip_suffix('}')) {
            let mut results = inner.split(',').map(|c| truthy(c.trim()));
            return if any {
                results.try_fold(false, |acc, r| r.map(|b| acc || b))
            } else {
                results.try_fold(true, |acc, r| r.map(|b| acc && b))
            };
        }
    }
    truthy(expr)
}

/// Like [`parse_cmd`], but keeps `cat=…` expressions whole for [`eval_cat`].
fn parse_d_cmd(v: &Value) -> (String, Vec<String>) {
    match v.as_str().and_then(|s| s.strip_prefix("cat=")) {
        Some(expr) => ("cat".into(), vec![expr.to_owned()]),
        None => parse_cmd(v),
    }
}

/// Evaluate `cat="$t.multicall=,t.url=,cat=|"`-style expressions (spike F10): per tracker,
/// concatenate each `t.*` value and `cat=` literal.
fn eval_cat(t: &SimTorrent, expr: &str, now: i64) -> R {
    let inner = expr
        .trim_matches('"')
        .strip_prefix("$t.multicall=,")
        .ok_or_else(|| {
            Fault::params(format!(
                "mock only supports cat over t.multicall, got {expr:?}"
            ))
        })?;
    let parts: Vec<&str> = inner.split(',').collect();
    let mut out = String::new();
    for tr in &t.trackers {
        for p in &parts {
            if let Some(lit) = p.strip_prefix("cat=") {
                out.push_str(lit);
            } else {
                match t_get(tr, p.trim_end_matches('='), now)? {
                    Value::Int(i) => out.push_str(&i.to_string()),
                    Value::String(s) => out.push_str(&s),
                    other => out.push_str(&format!("{other:?}")),
                }
            }
        }
    }
    Ok(Value::String(out))
}

/// `"d.custom.set=addtime,123"` → `("d.custom.set", ["addtime", "123"])`.
fn parse_cmd(v: &Value) -> (String, Vec<String>) {
    let s = v.as_str().unwrap_or_default();
    match s.split_once('=') {
        Some((name, "")) => (name.to_owned(), Vec::new()),
        Some((name, args)) => (name.to_owned(), split_args(args)),
        None => (s.to_owned(), Vec::new()),
    }
}

/// Splits command arguments on commas outside double quotes, as rtorrent
/// does: `"a,b",c` is two arguments, and `\"` or `\\` inside quotes is a
/// literal quote or backslash (W-S6 checked `"Fresh,new"` on 0.15.7).
fn split_args(args: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut chars = args.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => quoted = !quoted,
            '\\' if quoted => {
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            }
            ',' if !quoted => out.push(std::mem::take(&mut current)),
            _ => current.push(c),
        }
    }
    out.push(current);
    out
}

fn torrent_from_bytes(data: &[u8], now: i64) -> Option<SimTorrent> {
    let doc = bencode::decode(data)?;
    let hash = bencode::info_hash_hex(data)?;
    let info = doc.get("info")?;
    let name = String::from_utf8_lossy(info.get("name")?.as_bytes()?).into_owned();
    let piece = info.get("piece length")?.as_int()?;
    let mut t = SimTorrent::blank(hash, name.clone(), 0, piece, now);
    t.files = match info.get("files").and_then(|f| f.as_list()) {
        Some(files) => files
            .iter()
            .filter_map(|f| {
                let len = f.get("length")?.as_int()?;
                let path: Vec<String> = f
                    .get("path")?
                    .as_list()?
                    .iter()
                    .filter_map(|p| {
                        p.as_bytes()
                            .map(|b| String::from_utf8_lossy(b).into_owned())
                    })
                    .collect();
                Some(super::sim::SimFile {
                    path: path.join("/"),
                    size_bytes: len,
                    priority: 1,
                })
            })
            .collect(),
        None => vec![super::sim::SimFile {
            path: name,
            size_bytes: info.get("length")?.as_int()?,
            priority: 1,
        }],
    };
    t.size_bytes = t.files.iter().map(|f| f.size_bytes).sum();
    let announce = doc
        .get("announce")
        .and_then(|a| a.as_bytes())
        .map(|a| String::from_utf8_lossy(a).into_owned());
    if let Some(url) = announce {
        t.trackers.push(SimTracker {
            url,
            group: 0,
            enabled: true,
            scrape_complete: 0,
            scrape_incomplete: 0,
            failed: 0,
            success: 0,
            next_announce: now + 60,
        });
    }
    Some(t)
}

fn magnet_torrent(uri: &str, now: i64) -> Option<SimTorrent> {
    let query = uri.strip_prefix("magnet:?")?;
    let mut hash = None;
    let mut name = None;
    for pair in query.split('&') {
        let (k, v) = pair.split_once('=')?;
        match k {
            "xt" => {
                let h = v.strip_prefix("urn:btih:")?;
                hash = match h.len() {
                    40 => Some(h.to_uppercase()),
                    32 => base32_to_hex(h),
                    _ => None,
                };
            }
            "dn" => name = Some(v.replace('+', " ")),
            _ => {}
        }
    }
    let hash = hash?;
    let name = name.unwrap_or_else(|| hash.clone());
    Some(SimTorrent::magnet(hash, name, now))
}

fn base32_to_hex(s: &str) -> Option<String> {
    let mut bits = 0u64;
    let mut nbits = 0;
    let mut out = Vec::new();
    for c in s.bytes() {
        let v = match c.to_ascii_uppercase() {
            b'A'..=b'Z' => c.to_ascii_uppercase() - b'A',
            b'2'..=b'7' => c - b'2' + 26,
            _ => return None,
        };
        bits = (bits << 5) | v as u64;
        nbits += 5;
        if nbits >= 8 {
            nbits -= 8;
            out.push((bits >> nbits) as u8);
        }
    }
    Some(out.iter().map(|b| format!("{b:02X}")).collect())
}

#[cfg(test)]
mod tests {
    use super::split_args;

    #[test]
    fn command_arguments_respect_quotes() {
        assert_eq!(split_args("a,b"), ["a", "b"]);
        assert_eq!(
            split_args(r#""rstorrent.tags","Fresh,new""#),
            ["rstorrent.tags", "Fresh,new"]
        );
        assert_eq!(split_args(r#""Linux ISOs""#), ["Linux ISOs"]);
        assert_eq!(split_args(r#""say \"hi\", \\ok""#), [r#"say "hi", \ok"#]);
        assert_eq!(split_args(""), [""]);
    }
}
