//! RSS orchestration on desktop. Only confirmed additions become terminal.
use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;

use gpui::AppContext;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::*;
use crate::rss_feed::{self, Feed, Item, MAX_DOWNLOADS, Prepared};

const MAX_HISTORY: usize = 250;
const MAX_SEEN: usize = 1600;
const MAX_HASHES: usize = 5000;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct FeedStatus {
    pub checked: i64,
    pub error: String,
    pub initialized: bool,
    seen: Vec<String>,
    source: String,
    retry: HashMap<String, i64>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(crate) struct Outcome {
    pub at: i64,
    pub feed_id: String,
    pub server: String,
    pub title: String,
    pub rule: String,
    pub hash: String,
    pub status: String,
    pub message: String,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
struct Data {
    status: HashMap<String, FeedStatus>,
    known: Vec<String>,
    history: Vec<Outcome>,
}

struct Pending {
    item: String,
    source: String,
    wait_seconds: i64,
    hash: InfoHash,
    outcome: Outcome,
    sent: Instant,
    acknowledged: bool,
    duplicate: bool,
}

#[derive(Default)]
pub(super) struct RssRuntime {
    path: Option<PathBuf>,
    data: Data,
    attempted: HashMap<String, Instant>,
    scanning: HashSet<String>,
    pending: HashMap<(String, u64), Pending>,
    error: Option<String>,
    broken: bool,
}

struct Batch {
    keys: HashSet<String>,
    seen: Vec<String>,
    attempts: Vec<(Item, String, Prepared)>,
}

fn keep(values: &mut Vec<String>, entry: String, cap: usize) {
    if !values.contains(&entry) {
        values.push(entry);
    }
    if values.len() > cap {
        values.drain(..values.len() - cap);
    }
}

impl RssRuntime {
    fn open(path: PathBuf) -> Self {
        let mut state = Self {
            path: Some(path.clone()),
            ..Self::default()
        };
        match fs::read(path) {
            Ok(raw) => match serde_json::from_slice(&raw) {
                Ok(data) => state.data = data,
                Err(_) => state.broken = true,
            },
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => state.broken = true,
        }
        if state.broken {
            state.error=Some("RSS history could not be read. Automatic downloads are paused and the file was not overwritten.".into());
        }
        state
    }

    fn save(&mut self) -> bool {
        if self.broken {
            return false;
        }
        let Some(path) = &self.path else {
            return true;
        };
        let tmp = path.with_extension("rss.tmp");
        let result = (|| -> std::io::Result<()> {
            if let Some(dir) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                fs::create_dir_all(dir)?;
            }
            let mut file = OpenOptions::new()
                .create(true)
                .truncate(true)
                .write(true)
                .mode(0o600)
                .open(&tmp)?;
            serde_json::to_writer(&mut file, &self.data)?;
            file.flush()?;
            file.sync_all()?;
            fs::rename(&tmp, path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        self.error=result.err().map(|_|"Could not save RSS activity. Automatic downloads are paused until storage recovers.".into());
        self.error.is_none()
    }
}

fn source(feed: &Feed) -> String {
    Sha256::digest(format!("{}\0{}", feed.server, feed.url).as_bytes())[..16]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn scan(feed: &Feed, state: FeedStatus) -> Result<Batch, String> {
    let items = rss_feed::fetch(feed)?;
    plan(feed, state, items)
}

fn plan(feed: &Feed, state: FeedStatus, items: Vec<Item>) -> Result<Batch, String> {
    let rules = rss_feed::compile(&feed.rules)?;
    let mut batch = Batch {
        keys: items.iter().map(|i| i.key.clone()).collect(),
        seen: vec![],
        attempts: vec![],
    };
    if !state.initialized && !feed.include_existing {
        batch.seen = items.into_iter().map(|item| item.key).collect();
        return Ok(batch);
    }
    let now = blackbird_core::log::unix_now();
    for item in items.into_iter().rev() {
        if state.seen.contains(&item.key) || state.retry.get(&item.key).is_some_and(|at| *at > now)
        {
            continue;
        }
        match rss_feed::matching(&rules, &item.title) {
            None => batch.seen.push(item.key),
            Some(rule) if batch.attempts.len() < MAX_DOWNLOADS => {
                let ready = rss_feed::prepare(&item, rule, feed);
                batch.attempts.push((item, rule.name.clone(), ready));
            }
            _ => {}
        }
    }
    Ok(batch)
}

impl Shell {
    pub(super) fn open_rss(&mut self) {
        self.rss = RssRuntime::open(self.state_path.with_extension("rss.json"));
    }

    fn rss_engine(&self, server: &str) -> Option<EngineHandle> {
        if self.profile.as_ref().is_some_and(|p| p.name == server) {
            if matches!(self.connection, Some(ConnectionState::Connected(_))) {
                return self.engine.clone();
            }
            return None;
        }
        self.others
            .iter()
            .find(|s| s.profile.name == server && s.connected())
            .map(|s| s.engine.clone())
    }

    pub(super) fn publish_rss(&self, cx: &mut Context<Self>) {
        if let Some((settings, _)) = &self.settings {
            let statuses = self.rss.data.status.clone();
            let history = self.rss.data.history.clone();
            let error = self.rss.error.clone();
            settings.update(cx, |w, cx| w.set_rss_status(statuses, history, error, cx));
        }
    }

    pub(super) fn save_rss(&mut self, feeds: Vec<Feed>, cx: &mut Context<Self>) {
        let old = std::mem::replace(&mut self.state.rss_feeds, feeds);
        if let Err(error) = self.state.save(&self.state_path) {
            self.state.rss_feeds = old;
            if let Some((settings, _)) = &self.settings {
                settings.update(cx, |w, cx| {
                    w.rss_saved(Err(format!("Could not save subscriptions: {error}")), cx)
                });
            }
            return;
        }
        self.rss.data.status.retain(|id, _| {
            self.state.rss_feeds.iter().any(|new| {
                &new.id == id
                    && old
                        .iter()
                        .any(|f| f.id == *id && f.url == new.url && f.server == new.server)
            })
        });
        self.rss.attempted.retain(|id, _| {
            self.state
                .rss_feeds
                .iter()
                .any(|new| &new.id == id && old.contains(new))
        });
        self.rss.save();
        if let Some((settings, _)) = &self.settings {
            let feeds = self.state.rss_feeds.clone();
            settings.update(cx, |w, cx| w.rss_saved(Ok(feeds), cx));
        }
        self.publish_rss(cx);
    }

    pub(super) fn preview_rss(&mut self, feed: Feed, request: u64, cx: &mut Context<Self>) {
        let Some(window) = self.settings.as_ref().map(|(w, _)| w.clone()) else {
            return;
        };
        let task = cx.background_spawn(async move { rss_feed::preview(&feed) });
        cx.spawn(async move |_, cx| {
            let result = task.await;
            window.update(cx, |w, cx| w.set_rss_preview(request, result, cx));
        })
        .detach();
    }

    pub(super) fn check_rss(&mut self, id: &str, cx: &mut Context<Self>) {
        let saved = self
            .state
            .rss_feeds
            .iter()
            .find(|f| f.id == id && f.enabled)
            .cloned();
        let result = if let Some(feed) = saved {
            if self.rss_engine(&feed.server).is_none() {
                Err("Connect to the subscription's rTorrent server first.")
            } else if self.rss.scanning.contains(id)
                || self
                    .rss
                    .attempted
                    .get(id)
                    .is_some_and(|t| t.elapsed() < Duration::from_secs(10))
            {
                Err("This subscription was just checked.")
            } else {
                self.rss.attempted.remove(id);
                if let Some(status) = self.rss.data.status.get_mut(id) {
                    status.retry.clear();
                }
                self.tick_rss(&feed.server, cx);
                Ok("Check scheduled with the saved rules.")
            }
        } else {
            Err("Save and enable the subscription first.")
        };
        if let Some((window, _)) = &self.settings {
            window.update(cx, |w, cx| w.rss_notice(result.unwrap_or_else(|e| e), cx));
        }
    }

    pub(super) fn reset_rss_engine(&mut self, server: &str) {
        self.rss.pending.retain(|(name, _), _| name != server);
    }

    pub(super) fn rss_event(
        &mut self,
        server: &str,
        event: &Event,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Event::CommandDone { id, error } = event {
            let key = (server.to_owned(), *id);
            if let Some(pending) = self.rss.pending.get_mut(&key) {
                if error.as_deref().is_none_or(|e| e == "Already added") {
                    pending.acknowledged = true;
                    pending.duplicate = error.is_some();
                    self.confirm_rss(server, cx);
                } else if let Some(mut pending) = self.rss.pending.remove(&key) {
                    pending.outcome.status = "failed".into();
                    pending.outcome.message="rTorrent did not accept the add. Check the torrent log. Blackbird will retry.".into();
                    self.record_rss(
                        pending.item,
                        &pending.source,
                        pending.wait_seconds,
                        pending.outcome,
                        cx,
                    );
                }
                return true;
            }
        }
        if matches!(event, Event::Stats(_) | Event::Delta(_)) {
            self.confirm_rss(server, cx);
        }
        if matches!(event, Event::Stats(_)) {
            self.tick_rss(server, cx);
        }
        false
    }

    fn tick_rss(&mut self, server: &str, cx: &mut Context<Self>) {
        if self.rss.broken || self.rss.scanning.len() >= 2 || self.rss_engine(server).is_none() {
            return;
        }
        if self.rss.error.is_some() && !self.rss.save() {
            return;
        }
        let Some(feed) = self
            .state
            .rss_feeds
            .iter()
            .find(|feed| {
                feed.server == server
                    && feed.enabled
                    && !self.rss.scanning.contains(&feed.id)
                    && self.rss.attempted.get(&feed.id).is_none_or(|t| {
                        t.elapsed() >= Duration::from_secs(feed.interval.clamp(5, 1440) * 60)
                    })
            })
            .cloned()
        else {
            return;
        };
        self.rss.attempted.insert(feed.id.clone(), Instant::now());
        self.rss.scanning.insert(feed.id.clone());
        let status = self
            .rss
            .data
            .status
            .get(&feed.id)
            .filter(|state| state.source == source(&feed))
            .cloned()
            .unwrap_or_default();
        let copy = feed.clone();
        let task = cx.background_spawn(async move { scan(&copy, status) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| this.finish_scan(feed, result, cx));
        })
        .detach();
    }

    fn finish_scan(&mut self, feed: Feed, result: Result<Batch, String>, cx: &mut Context<Self>) {
        self.rss.scanning.remove(&feed.id);
        if !self.state.rss_feeds.contains(&feed) || !feed.enabled {
            return;
        }
        let Some(engine) = self.rss_engine(&feed.server) else {
            return;
        };
        let stamp = source(&feed);
        let wait = (feed.interval.clamp(5, 1440) * 120) as i64;
        let status = self.rss.data.status.entry(feed.id.clone()).or_default();
        if status.source != stamp {
            *status = FeedStatus {
                source: stamp.clone(),
                ..Default::default()
            };
        }
        status.checked = blackbird_core::log::unix_now();
        let batch = match result {
            Ok(batch) => {
                status.error.clear();
                batch
            }
            Err(error) => {
                if status.error != error {
                    self.support_journal.append(super::support_view::Entry::new(
                        "Automation",
                        "warn",
                        &feed.server,
                        "RSS feed check failed",
                        &error,
                    ));
                }
                status.error = error;
                self.rss.save();
                self.publish_rss(cx);
                return;
            }
        };
        status.initialized = true;
        status.retry.retain(|key, _| batch.keys.contains(key));
        for item in batch.seen {
            keep(&mut status.seen, item, MAX_SEEN);
        }
        if !self.rss.save() {
            self.publish_rss(cx);
            return;
        }
        for (item, rule, ready) in batch.attempts {
            if self.rss.error.is_some() {
                break;
            }
            let mut outcome = Outcome {
                at: blackbird_core::log::unix_now(),
                feed_id: feed.id.clone(),
                server: feed.server.clone(),
                title: item.title,
                rule,
                hash: String::new(),
                status: String::new(),
                message: String::new(),
            };
            match ready {
                Prepared::Skipped(message) => {
                    outcome.status = "skipped".into();
                    outcome.message = message;
                }
                Prepared::Failed(message) => {
                    outcome.status = "failed".into();
                    outcome.message = message;
                }
                Prepared::Download(hash, request) => {
                    outcome.hash = hash.to_string();
                    if self.rss.pending.values().any(|pending| {
                        pending.hash == hash && pending.outcome.server == feed.server
                    }) {
                        continue;
                    }
                    let seen = self
                        .rss
                        .data
                        .known
                        .contains(&format!("{}\0{hash}", feed.server));
                    if seen || engine.store.read().unwrap().id(&hash).is_some() {
                        outcome.status = "duplicate".into();
                        outcome.message = if seen {
                            "An RSS subscription already processed this torrent."
                        } else {
                            "This torrent is already in rTorrent."
                        }
                        .into();
                    } else {
                        let id = engine.send(Action::Add(request), vec![]);
                        self.rss.pending.insert(
                            (feed.server.clone(), id),
                            Pending {
                                item: item.key,
                                source: stamp.clone(),
                                wait_seconds: wait,
                                hash,
                                outcome,
                                sent: Instant::now(),
                                acknowledged: false,
                                duplicate: false,
                            },
                        );
                        continue;
                    }
                }
            }
            self.record_rss(item.key, &stamp, wait, outcome, cx);
        }
        self.publish_rss(cx);
    }

    fn confirm_rss(&mut self, server: &str, cx: &mut Context<Self>) {
        if self.rss.pending.is_empty() {
            return;
        }
        let Some(engine) = self.rss_engine(server) else {
            return;
        };
        let ready: Vec<_> = {
            let inventory = engine.store.read().unwrap();
            self.rss
                .pending
                .iter()
                .filter_map(|(key, item)| {
                    if key.0 != server {
                        return None;
                    }
                    let done = item.acknowledged && inventory.id(&item.hash).is_some();
                    (done || item.sent.elapsed() >= Duration::from_secs(35))
                        .then(|| (key.clone(), done))
                })
                .collect()
        };
        for (key, confirmed) in ready {
            let mut pending = self.rss.pending.remove(&key).unwrap();
            let (status, msg) = if confirmed {
                if pending.duplicate {
                    ("duplicate", "This torrent is already in rTorrent.")
                } else {
                    (
                        "added",
                        "Sent to rTorrent through the normal add and queue path.",
                    )
                }
            } else {
                (
                    "failed",
                    "rTorrent did not confirm the add. Blackbird will retry.",
                )
            };
            pending.outcome.status = status.into();
            pending.outcome.message = msg.into();
            self.record_rss(
                pending.item,
                &pending.source,
                pending.wait_seconds,
                pending.outcome,
                cx,
            );
        }
    }

    fn record_rss(
        &mut self,
        item: String,
        stamp: &str,
        wait: i64,
        mut outcome: Outcome,
        cx: &mut Context<Self>,
    ) {
        outcome.at = blackbird_core::log::unix_now();
        if let Some(status) = self
            .rss
            .data
            .status
            .get_mut(&outcome.feed_id)
            .filter(|s| s.source == stamp)
        {
            if outcome.status == "failed" {
                status.retry.insert(item, outcome.at + wait);
            } else {
                status.retry.remove(&item);
                keep(&mut status.seen, item, MAX_SEEN);
            }
        }
        if matches!(outcome.status.as_str(), "added" | "duplicate") {
            keep(
                &mut self.rss.data.known,
                format!("{}\0{}", outcome.server, outcome.hash),
                MAX_HASHES,
            );
        }
        let log = &mut self.rss.data.history;
        if let Some(i) = log.iter().position(|item| {
            item.feed_id == outcome.feed_id
                && item.title == outcome.title
                && item.hash == outcome.hash
                && item.status == outcome.status
        }) {
            log.remove(i);
        }
        let mut event = super::support_view::Entry::new(
            "Automation",
            if matches!(outcome.status.as_str(), "skipped" | "failed") {
                "warn"
            } else {
                "info"
            },
            &outcome.server,
            "RSS download outcome",
            &format!(
                "RSS · {} · {} — {}",
                outcome.status, outcome.title, outcome.message
            ),
        );
        if !outcome.hash.is_empty() {
            event.hash = Some(outcome.hash.clone());
        }
        self.support_journal.append(event);
        log.insert(0, outcome);
        log.truncate(MAX_HISTORY);
        self.rss.save();
        self.publish_rss(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rss_feed::Rule;
    use rtorrent_rpc::cmd::LoadOption;

    #[test]
    fn baseline_survives_restart_and_new_match_preserves_add_options() {
        let path = tempfile::tempdir().unwrap();
        let ledger = path.path().join("rss.json");
        let feed = Feed {
            id: "feed-1".into(),
            server: "seedbox".into(),
            url: "https://example.test/rss?passkey=secret".into(),
            rules: vec![Rule {
                name: "Episodes".into(),
                include: "show 1080p".into(),
                exclude: "sample".into(),
                destination: "/downloads/TV".into(),
                label: "TV".into(),
                tags: "rss".into(),
                start: false,
                ..Rule::default()
            }],
            ..Feed::default()
        };
        let entry = |key: &str, title: &str| Item {
            key: key.into(),
            title: title.into(),
            link: "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567".into(),
        };
        let old = entry("old", "Show S01E01 1080p");
        let baseline = plan(&feed, FeedStatus::default(), vec![old.clone()]).unwrap();
        assert!(baseline.attempts.is_empty());
        let mut runtime = RssRuntime::open(ledger.clone());
        runtime.data.status.insert(
            feed.id.clone(),
            FeedStatus {
                initialized: true,
                seen: baseline.seen,
                source: source(&feed),
                ..FeedStatus::default()
            },
        );
        assert!(runtime.save());
        assert!(!fs::read_to_string(&ledger).unwrap().contains("passkey"));
        let runtime = RssRuntime::open(ledger);
        let batch = plan(
            &feed,
            runtime.data.status[&feed.id].clone(),
            vec![
                entry("new", "SHOW S01E02 1080p"),
                entry("sample", "Show S01E02 1080p Sample"),
                old,
            ],
        )
        .unwrap();
        assert_eq!(batch.seen, ["sample"]);
        let [(item, rule, Prepared::Download(_, request))] = batch.attempts.as_slice() else {
            panic!("only the new matching item should be prepared for add");
        };
        assert_eq!((&*item.key, &**rule), ("new", "Episodes"));
        assert!(!request.start);
        assert!(
            request
                .options
                .contains(&LoadOption::Directory("/downloads/TV".into()))
        );
        assert!(request.options.contains(&LoadOption::Label("TV".into())));
        assert!(
            request
                .options
                .contains(&LoadOption::Custom("rstorrent.tags".into(), "rss".into()))
        );
    }
}
