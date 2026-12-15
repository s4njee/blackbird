use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex};

use blackbird_core::activity::Sample;
use gpui::AppContext;
use sha2::{Digest, Sha256};

use super::*;
use crate::activity_ledger::{HistoryFilter, HistoryReport, Ledger, TrafficFilter, TrafficReport};

#[derive(Clone)]
pub(crate) enum Query {
    Traffic(TrafficFilter),
    History(HistoryFilter),
}

pub(crate) enum Report {
    Traffic(TrafficReport),
    History(HistoryReport, HashSet<String>),
}

type Book = Arc<Mutex<Option<Ledger>>>;

#[derive(Default)]
pub(super) struct ActivityRuntime {
    books: HashMap<PathBuf, Book>,
}

impl ActivityRuntime {
    fn file(state: &std::path::Path, profile: &Profile) -> PathBuf {
        let key = Sha256::digest(
            format!(
                "{}\n{}",
                profile.url,
                profile.user.as_deref().unwrap_or_default()
            )
            .as_bytes(),
        );
        state.with_extension("activity").join(format!(
            "{}.json",
            key[..16]
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        ))
    }

    fn book(&mut self, path: &Path) -> Book {
        self.books.entry(path.to_path_buf()).or_default().clone()
    }
}

impl Shell {
    fn activity_source(&self, server: &str) -> Option<(&Profile, Arc<RwLock<Store>>)> {
        if let Some(profile) = self.profile.as_ref().filter(|p| p.name == server) {
            return Some((profile, self.store.clone()));
        }
        self.others
            .iter()
            .find(|item| item.profile.name == server)
            .map(|item| (&item.profile, item.store.clone()))
    }

    pub(super) fn record_activity(&mut self, server: &str, sample: Sample, cx: &mut Context<Self>) {
        let Some((profile, _)) = self.activity_source(server) else {
            return;
        };
        let path = ActivityRuntime::file(&self.state_path, profile);
        let book = self.activity.book(&path);
        let server = server.to_owned();
        let work = cx.background_spawn(async move {
            book.lock()
                .unwrap()
                .get_or_insert_with(|| Ledger::open(path))
                .record(sample);
        });
        cx.spawn(async move |this, cx| {
            work.await;
            let _ = this.update(cx, |this, cx| {
                if this.profile.as_ref().is_some_and(|p| p.name == server)
                    && let Some((settings, _)) = &this.settings
                {
                    settings.update(cx, |w, cx| w.activity_changed(cx));
                }
            });
        })
        .detach();
    }

    pub(super) fn read_activity(
        &mut self,
        server: &str,
        query: Query,
        request: u64,
        cx: &mut Context<Self>,
    ) {
        let Some(settings) = self.settings.as_ref().map(|(w, _)| w.clone()) else {
            return;
        };
        let Some((profile, store)) = self.activity_source(server) else {
            settings.update(cx, |w, cx| {
                w.set_activity_report(
                    request,
                    match query {
                        Query::Traffic(_) => Report::Traffic(TrafficReport::default()),
                        Query::History(_) => {
                            Report::History(HistoryReport::default(), HashSet::new())
                        }
                    },
                    cx,
                )
            });
            return;
        };
        let path = ActivityRuntime::file(&self.state_path, profile);
        let book = self.activity.book(&path);
        let work = cx.background_spawn(async move {
            let mut book = book.lock().unwrap();
            let ledger = book.get_or_insert_with(|| Ledger::open(path));
            match query {
                Query::Traffic(filter) => Report::Traffic(ledger.traffic(&filter)),
                Query::History(filter) => {
                    let rows = ledger.history(&filter, 100);
                    let live = {
                        let current = store.read().unwrap();
                        rows.rows
                            .iter()
                            .filter_map(|item| {
                                item.hash
                                    .parse::<InfoHash>()
                                    .ok()
                                    .filter(|hash| current.id(hash).is_some())
                                    .map(|_| item.hash.clone())
                            })
                            .collect()
                    };
                    Report::History(rows, live)
                }
            }
        });
        cx.spawn(async move |_, cx| {
            let report = work.await;
            settings.update(cx, |w, cx| w.set_activity_report(request, report, cx));
        })
        .detach();
    }

    pub(super) fn save_activity_csv(&mut self, server: &str, query: Query, cx: &mut Context<Self>) {
        let Some((profile, _)) = self.activity_source(server) else {
            return;
        };
        let path = ActivityRuntime::file(&self.state_path, profile);
        let book = self.activity.book(&path);
        let name = match query {
            Query::Traffic(_) => "blackbird-traffic.csv",
            Query::History(_) => "blackbird-torrent-history.csv",
        };
        let dialog = cx.prompt_for_new_path(&dirs::home_dir().unwrap_or_default(), Some(name));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(target))) = dialog.await else {
                return;
            };
            let job = cx.background_executor().spawn(async move {
                let csv = {
                    let mut book = book.lock().unwrap();
                    let ledger = book.get_or_insert_with(|| Ledger::open(path));
                    match query {
                        Query::Traffic(q) => ledger.export_traffic(&q),
                        Query::History(q) => ledger.export_history(&q),
                    }
                };
                std::fs::write(target, csv)
            });
            let result = job.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(()) => this.toast("Activity CSV saved", false),
                    Err(error) => this.toast(format!("Could not save activity CSV: {error}"), true),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
