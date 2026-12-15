//! Read-only counter samples for the desktop activity collector. The CLI never opts in.
use rtorrent_rpc::cmd::{self, DownloadField as D};
use rtorrent_rpc::{Call, Client, Error, Value};

use crate::engine::Engine;
use crate::{Event, InfoHash};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Bytes {
    pub down: u64,
    pub up: u64,
}

impl Bytes {
    pub fn delta(self, prev: Self) -> Self {
        Self {
            down: self.down.saturating_sub(prev.down),
            up: self.up.saturating_sub(prev.up),
        }
    }

    pub fn plus(self, other: Self) -> Self {
        Self {
            down: self.down.saturating_add(other.down),
            up: self.up.saturating_add(other.up),
        }
    }

    pub fn any(self) -> bool {
        self.down != 0 || self.up != 0
    }
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct TorrentSample {
    pub hash: String,
    pub name: String,
    pub label: String,
    pub tracker: String,
    pub loaded: i64,
    pub complete: bool,
    #[serde(default)]
    pub finished: bool,
    pub counters: Bytes,
}

#[derive(Debug, Clone)]
pub struct Sample {
    pub at: i64,
    pub process: String,
    pub global: Option<Bytes>,
    pub torrents: Option<Vec<TorrentSample>>,
}

fn num(value: &Value) -> Option<u64> {
    value.as_i64().and_then(|i| u64::try_from(i).ok())
}

fn row(value: &Value) -> Option<TorrentSample> {
    let Value::Array(fields) = value else {
        return None;
    };
    let [hash, name, label, trackers, loaded, complete, down, up] = fields.as_slice() else {
        return None;
    };
    let primary = trackers
        .as_str()?
        .split('|')
        .next()
        .unwrap_or_default()
        .trim();
    let tracker = if primary.contains("://") {
        crate::rows::tracker_host(primary)
            .trim_end_matches('.')
            .to_lowercase()
    } else {
        String::new()
    };
    Some(TorrentSample {
        hash: hash.as_str()?.parse::<InfoHash>().ok()?.to_string(),
        name: name.as_str()?.into(),
        label: label.as_str()?.into(),
        tracker,
        loaded: loaded.as_i64()?,
        complete: complete.as_i64()? != 0,
        finished: false,
        counters: Bytes {
            down: num(down)?,
            up: num(up)?,
        },
    })
}

const INSTANCE: &str = "rstorrent.activity.instance";

fn marker(result: Option<&Value>) -> Option<&str> {
    result?
        .as_str()
        .filter(|s| (16..=64).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_alphanumeric()))
}

impl Engine {
    pub(crate) async fn poll_activity(&mut self, client: &Client) -> Result<(), Error> {
        let calls = [
            Call::new(INSTANCE, vec![]),
            Call::new("system.pid", vec![]),
            cmd::throttle::global_down_total(),
            cmd::throttle::global_up_total(),
            cmd::d::multicall2(
                "main",
                &[
                    D::Hash,
                    D::Name,
                    D::Custom1,
                    D::TrackerUrls,
                    D::LoadDate,
                    D::Complete,
                    D::DownTotal,
                    D::UpTotal,
                ],
            ),
        ];
        let at = crate::log::unix_now();
        let mut results = self.timed(client.multicall(&calls)).await?;
        let missing = marker(results.first().and_then(|v| v.as_ref().ok())).is_none();
        if missing && self.activity_try_marker {
            self.activity_try_marker = false;
            let nonce = sha1_smol::Sha1::from(format!("{}:{at}", self.activity_process).as_bytes())
                .digest()
                .to_string();
            // Insert-only, volatile in the daemon. Read the winning marker if
            // another collector was already inserting it.
            let install = Call::new(
                "method.insert",
                vec!["".into(), INSTANCE.into(), "string".into(), nonce.into()],
            );
            let _ = self.timed(client.run(&install)).await;
            results = self.timed(client.multicall(&calls)).await?;
        }
        let get = |i: usize| results.get(i)?.as_ref().ok();
        let process = if let Some(marker) = marker(get(0)) {
            self.activity_try_marker = true;
            format!("instance:{marker}")
        } else {
            let pid = get(1).and_then(num).unwrap_or_default();
            format!("{}:{pid}", self.activity_process)
        };
        let global = get(2)
            .and_then(num)
            .zip(get(3).and_then(num))
            .map(|(down, up)| Bytes { down, up });
        let torrents = match get(4) {
            Some(Value::Array(rows)) => rows.iter().map(row).collect::<Option<Vec<_>>>(),
            _ => None,
        };
        if global.is_some() || torrents.is_some() {
            self.emit(Event::Activity(Sample {
                at,
                process,
                global,
                torrents,
            }));
        }
        Ok(())
    }
}
