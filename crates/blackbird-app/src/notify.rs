//! Desktop notifications (plan E9.3, frame 2b in E25.6). The rules are pure functions over a
//! server's store changes, so they can be tested; [`deliver`] shows the result.
//!
//! - **Finished**: a download became complete. One torrent: its name, size and final
//!   location (where move-on-complete puts it), with Show in folder and Copy path where the
//!   notification server supports actions. Several at once: a count and the first names.
//! - **Error**: a torrent went into an error state.
//! - **Trackers failing**: every enabled tracker of a torrent started failing.
//! - **Disk almost full**: the downloads disk passed 90% (again once it went below 88%).
//! - **Connection lost**: a server that was connected dropped.
//!
//! Each is a preference; a sound is optional. Notifications wait 10 s after connecting, so
//! the first sync doesn't announce what was already true.

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use blackbird_core::store::{Store, flag};
use blackbird_core::{InfoHash, Status, StoreDelta, format};

/// Which notifications to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Prefs {
    pub complete: bool,
    pub errors: bool,
    pub trackers: bool,
    pub disk: bool,
    pub connection: bool,
    pub sound: bool,
}

/// One notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub title: String,
    pub body: String,
    /// "Show in folder" and "Copy path" for this location.
    pub location: Option<Location>,
}

/// A finished download's place: as the daemon sees it, and here when it's reachable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    pub daemon: String,
    pub local: Option<PathBuf>,
}

/// What to do when an action button is pressed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Reveal(PathBuf),
    Copy(String),
}

/// A server's notification state: what it has already said.
#[derive(Debug, Default)]
pub struct Watch {
    /// Quiet until then (set when the server connects).
    pub after: Option<Instant>,
    failing: HashSet<InfoHash>,
    was_connected: bool,
    disk_armed: bool,
    disk_checked: Option<Instant>,
}

impl Watch {
    /// The server connected: rules start again after the first sync has settled.
    pub fn connected(&mut self) {
        self.after = Some(Instant::now() + Duration::from_secs(10));
        self.was_connected = true;
        self.disk_armed = true;
    }

    fn live(&self) -> bool {
        self.after.is_some_and(|t| Instant::now() >= t)
    }

    /// The connection dropped: one note, until it connects again.
    pub fn lost(&mut self, server: &str, error: &str, prefs: &Prefs) -> Option<Note> {
        if !std::mem::take(&mut self.was_connected) || !prefs.connection {
            return None;
        }
        Some(Note {
            title: format!("Lost connection to {server}"),
            body: if error.is_empty() {
                "Reconnecting…".into()
            } else {
                format!("{error}. Reconnecting…")
            },
            location: None,
        })
    }

    /// Notes for a batch of store changes on `server`.
    pub fn delta(
        &mut self,
        store: &Store,
        d: &StoreDelta,
        prefs: &Prefs,
        place: &dyn Fn(&str, &str, &str) -> Location,
    ) -> Vec<Note> {
        // Keep the failing set current even while quiet, so the first sync doesn't count.
        let mut newly_failing = Vec::new();
        for (id, _) in &d.changed {
            let (h, c) = (store.hot(*id), store.cold(*id));
            if h.has(flag::TRACKERS_FAILING) {
                if self.failing.insert(c.hash) {
                    newly_failing.push(c.name.to_string());
                }
            } else {
                self.failing.remove(&c.hash);
            }
        }
        if !self.live() {
            return Vec::new();
        }
        let mut done = Vec::new();
        let mut failed = Vec::new();
        for (id, before, after) in &d.transitions {
            let finished = matches!(after, Status::Seeding | Status::Completed)
                && matches!(before, Status::Downloading | Status::Stalled);
            if finished && prefs.complete {
                done.push(*id);
            } else if *after == Status::Errored && *before != Status::Errored && prefs.errors {
                failed.push(*id);
            }
        }
        let mut notes = Vec::new();
        match done.as_slice() {
            [] => {}
            [id] => {
                let (h, c) = (store.hot(*id), store.cold(*id));
                let location = place(&c.directory, &c.category, &c.name);
                notes.push(Note {
                    title: "Download finished".into(),
                    body: format!(
                        "{}\n{} · {}",
                        c.name,
                        format::bytes(h.size),
                        location.daemon
                    ),
                    location: Some(location),
                });
            }
            many => notes.push(Note {
                title: format!("{} downloads finished", many.len()),
                body: names(store, many),
                location: None,
            }),
        }
        match failed.as_slice() {
            [] => {}
            [id] => {
                let c = store.cold(*id);
                notes.push(Note {
                    title: "Torrent error".into(),
                    body: if c.message.is_empty() {
                        c.name.to_string()
                    } else {
                        format!("{}\n{}", c.name, c.message)
                    },
                    location: None,
                });
            }
            many => notes.push(Note {
                title: format!("{} torrents have errors", many.len()),
                body: names(store, many),
                location: None,
            }),
        }
        if prefs.trackers && !newly_failing.is_empty() {
            notes.push(Note {
                title: if newly_failing.len() == 1 {
                    "Trackers not working".into()
                } else {
                    format!("Trackers not working for {} torrents", newly_failing.len())
                },
                body: newly_failing
                    .iter()
                    .take(3)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("\n"),
                location: None,
            });
        }
        notes
    }

    /// The downloads disk's use (0–1): a note when it passes 90%, at most once a minute.
    pub fn disk(&mut self, path: &str, used: f32, prefs: &Prefs) -> Option<Note> {
        if self
            .disk_checked
            .is_some_and(|t| t.elapsed() < Duration::from_secs(60))
        {
            return None;
        }
        self.disk_checked = Some(Instant::now());
        if used < 0.88 {
            self.disk_armed = true;
            return None;
        }
        if used < 0.90 || !std::mem::take(&mut self.disk_armed) || !prefs.disk {
            return None;
        }
        Some(Note {
            title: "Disk almost full".into(),
            body: format!("{path} is {:.0}% full", used * 100.),
            location: None,
        })
    }
}

fn names(store: &Store, ids: &[blackbird_core::store::RowId]) -> String {
    let mut lines: Vec<String> = ids
        .iter()
        .take(3)
        .map(|id| store.cold(*id).name.to_string())
        .collect();
    if ids.len() > 3 {
        lines.push(format!("and {} more", ids.len() - 3));
    }
    lines.join("\n")
}

/// Where a finished download ends up: move-on-complete's folder (`{label}` filled in) when
/// one is set, else its own folder.
pub fn final_dir(directory: &str, category: &str, template: &str) -> String {
    let template = template.trim();
    if template.is_empty() {
        directory.to_owned()
    } else {
        template.replace("{label}", category).replace("//", "/")
    }
}

/// Show the notes (off the UI thread: D-Bus calls block). Action buttons, where the server
/// has them, send their command back through `tx`.
pub fn deliver(notes: Vec<Note>, prefs: Prefs, tx: async_channel::Sender<Command>) {
    if notes.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        #[cfg(all(unix, not(target_os = "macos")))]
        let actions = notify_rust::get_capabilities()
            .map(|c| c.iter().any(|c| c == "actions"))
            .unwrap_or(false);
        for note in notes {
            let mut n = notify_rust::Notification::new();
            n.appname("Blackbird").summary(&note.title).body(&note.body);
            if prefs.sound {
                #[cfg(target_os = "macos")]
                n.sound_name("Default");
                #[cfg(not(target_os = "macos"))]
                n.sound_name("complete");
            }
            #[cfg(all(unix, not(target_os = "macos")))]
            {
                n.icon("blackbird");
                if actions && let Some(loc) = &note.location {
                    if loc.local.is_some() {
                        n.action("reveal", "Show in folder");
                    }
                    n.action("copy", "Copy path");
                }
                match n.show() {
                    Ok(handle) if actions && note.location.is_some() => {
                        let loc = note.location.clone().unwrap();
                        let tx = tx.clone();
                        // Waiting for a click blocks; each note gets its own thread.
                        std::thread::spawn(move || {
                            handle.wait_for_action(|action| {
                                let cmd = match action {
                                    "reveal" => loc.local.clone().map(Command::Reveal),
                                    "copy" => Some(Command::Copy(loc.daemon.clone())),
                                    _ => None,
                                };
                                if let Some(c) = cmd {
                                    let _ = tx.send_blocking(c);
                                }
                            });
                        });
                    }
                    Ok(_) => {}
                    Err(e) => tracing::debug!("notification: {e}"),
                }
            }
            #[cfg(not(all(unix, not(target_os = "macos"))))]
            {
                let _ = &tx;
                if let Err(e) = n.show() {
                    tracing::debug!("notification: {e}");
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use blackbird_core::rows::{SlimRow, StaticRow, SwarmRow};
    use blackbird_core::store::Scope;

    fn hash(i: usize) -> String {
        format!("{i:040X}")
    }

    fn prefs() -> Prefs {
        Prefs {
            complete: true,
            errors: true,
            trackers: true,
            disk: true,
            connection: true,
            sound: false,
        }
    }

    fn store(n: usize) -> Store {
        let mut s = Store::default();
        let now = Instant::now();
        s.apply_slim(
            (0..n)
                .map(|i| SlimRow {
                    hash: hash(i),
                    state: 1,
                    open: true,
                    active: true,
                    completed_bytes: 10,
                    ..Default::default()
                })
                .collect(),
            Scope::All,
            now,
        );
        s.apply_static(
            (0..n)
                .map(|i| StaticRow {
                    hash: hash(i),
                    name: format!("torrent {i}"),
                    size_bytes: 100,
                    directory: "/downloads/incoming".into(),
                    category: "iso".into(),
                    ..Default::default()
                })
                .collect(),
            now,
        );
        s
    }

    fn place(dir: &str, label: &str, _: &str) -> Location {
        Location {
            daemon: final_dir(dir, label, "/downloads/done/{label}"),
            local: None,
        }
    }

    fn live() -> Watch {
        Watch {
            after: Some(Instant::now() - Duration::from_secs(1)),
            was_connected: true,
            disk_armed: true,
            ..Default::default()
        }
    }

    /// Finish the first `n` torrents.
    fn finish(s: &mut Store, n: usize) -> StoreDelta {
        let rows = (0..n)
            .map(|i| SlimRow {
                hash: hash(i),
                state: 1,
                open: true,
                active: true,
                complete: true,
                completed_bytes: 100,
                ..Default::default()
            })
            .collect();
        s.apply_slim(rows, Scope::Subset, Instant::now())
    }

    #[test]
    fn one_finished_download_names_its_final_place() {
        let mut s = store(3);
        let d = finish(&mut s, 1);
        let notes = live().delta(&s, &d, &prefs(), &place);
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].title, "Download finished");
        assert!(
            notes[0]
                .body
                .starts_with("torrent 0\n100 B · /downloads/done/iso"),
            "{}",
            notes[0].body
        );
        assert!(notes[0].location.is_some());
    }

    #[test]
    fn several_at_once_are_one_note() {
        let mut s = store(5);
        let d = finish(&mut s, 5);
        let notes = live().delta(&s, &d, &prefs(), &place);
        assert_eq!(notes[0].title, "5 downloads finished");
        assert!(notes[0].body.ends_with("and 2 more"));
    }

    #[test]
    fn quiet_while_settling_and_when_turned_off() {
        let mut s = store(2);
        let d = finish(&mut s, 1);
        let mut settling = Watch::default();
        settling.connected();
        assert!(settling.delta(&s, &d, &prefs(), &place).is_empty());
        let off = Prefs {
            complete: false,
            ..prefs()
        };
        let mut s = store(2);
        let d = finish(&mut s, 1);
        assert!(live().delta(&s, &d, &off, &place).is_empty());
    }

    #[test]
    fn trackers_failing_notes_once() {
        let mut s = store(2);
        // One enabled tracker with `failures` failed announces (the swarm poll's format).
        let failing = |s: &mut Store, failures: i64| {
            s.apply_swarm(
                vec![SwarmRow {
                    hash: hash(0),
                    scrape: format!("1:5:5:{failures}|"),
                }],
                Instant::now(),
            )
        };
        let mut w = live();
        let d = failing(&mut s, 3);
        let notes = w.delta(&s, &d, &prefs(), &place);
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert_eq!(notes[0].title, "Trackers not working");
        let d = failing(&mut s, 4);
        assert!(
            w.delta(&s, &d, &prefs(), &place).is_empty(),
            "still failing: no repeat"
        );
        let d = failing(&mut s, 0);
        assert!(w.delta(&s, &d, &prefs(), &place).is_empty());
        let d = failing(&mut s, 1);
        assert_eq!(w.delta(&s, &d, &prefs(), &place).len(), 1, "failing again");
    }

    #[test]
    fn disk_and_connection_rules() {
        let mut w = live();
        assert!(w.disk("/downloads", 0.85, &prefs()).is_none());
        w.disk_checked = None;
        let n = w.disk("/downloads", 0.93, &prefs()).expect("over 90%");
        assert_eq!(n.body, "/downloads is 93% full");
        w.disk_checked = None;
        assert!(w.disk("/downloads", 0.95, &prefs()).is_none(), "once");
        w.disk_checked = None;
        assert!(w.disk("/downloads", 0.80, &prefs()).is_none());
        w.disk_checked = None;
        assert!(
            w.disk("/downloads", 0.91, &prefs()).is_some(),
            "re-armed below 88%"
        );

        let mut w = live();
        let n = w.lost("seedbox", "connection refused", &prefs()).unwrap();
        assert_eq!(n.title, "Lost connection to seedbox");
        assert!(w.lost("seedbox", "", &prefs()).is_none(), "once per drop");
        w.connected();
        assert!(w.lost("seedbox", "", &prefs()).is_some());
    }

    #[test]
    fn final_dir_fills_the_label() {
        assert_eq!(final_dir("/a/b", "iso", "/done/{label}"), "/done/iso");
        assert_eq!(final_dir("/a/b", "", "/done/{label}"), "/done/");
        assert_eq!(final_dir("/a/b", "iso", ""), "/a/b");
    }
}
