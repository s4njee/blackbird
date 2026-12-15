//! Several servers at once (plan E25.1). The server in front uses the shell's own fields
//! (engine, store, connection, global stats), so everything else in the shell works on it
//! unchanged; the others wait here with their engines in background mode (Global and Active
//! every 10 s, the full list every 2 minutes), which keeps the source list's counts and the
//! notifications current. Switching swaps the two without restarting either engine.

use std::sync::{Arc, RwLock};

use blackbird_core::engine::{ConnectionState, GlobalStats, PollStats};
use blackbird_core::{EngineHandle, Event, Profile, Store, engine};
use gpui::Context;

use super::Shell;
use crate::table::view::Phase;

/// A connected server that isn't in front.
pub(super) struct Server {
    pub profile: Profile,
    pub engine: EngineHandle,
    pub store: Arc<RwLock<Store>>,
    pub connection: Option<ConnectionState>,
    pub global: GlobalStats,
    pub stats: Option<PollStats>,
    /// Its notifications' state and move-on-complete folder (E25.6).
    pub watch: crate::notify::Watch,
    pub move_template: String,
}

impl Server {
    pub fn connected(&self) -> bool {
        matches!(self.connection, Some(ConnectionState::Connected(_)))
    }
}

/// A row of the source list's Servers section.
pub(super) struct ServerRow {
    pub name: String,
    pub active: bool,
    pub connected: bool,
    pub torrents: usize,
}

impl Shell {
    /// Start an engine for `profile` and forward its events, tagged with the profile's name.
    pub(super) fn spawn_engine(
        &mut self,
        profile: &Profile,
        password: Option<String>,
        cx: &mut Context<Self>,
    ) -> EngineHandle {
        self.autotools.reset(&profile.name);
        self.reset_rss_engine(&profile.name);
        self.disk_space.reset(&profile.name);
        self.extraction.connect(profile, password.as_deref());
        let (eng, handle, events) = engine(
            profile.clone(),
            password,
            self.state.polling.engine_config(),
        );
        handle.enable_support_events();
        handle.enable_activity();
        cx.background_executor().spawn(eng.run()).detach();
        let name = profile.name.clone();
        let task = cx.spawn(async move |this, cx| {
            while let Ok(ev) = events.recv().await {
                if this
                    .update(cx, |this, cx| this.on_server_event(&name, ev, cx))
                    .is_err()
                {
                    break;
                }
            }
        });
        if !self.server_order.contains(&profile.name) {
            self.server_order.push(profile.name.clone());
        }
        // Dropping a previous task for the same name stops its forwarding, and with it the
        // engine (its command channel closes once the handle is gone too).
        self.tasks.insert(profile.name.clone(), task);
        handle.set_queue(self.state.queue.config());
        handle.set_transfer_schedule(self.state.transfer_schedules.get(&profile.name).cloned());
        handle
    }

    /// Connect `profile` in the background (a "connect at launch" profile, E25.1).
    pub(super) fn connect_background(
        &mut self,
        profile: Profile,
        password: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self
            .profile
            .as_ref()
            .is_some_and(|p| p.name == profile.name)
            || self.others.iter().any(|s| s.profile.name == profile.name)
        {
            return;
        }
        let handle = self.spawn_engine(&profile, password, cx);
        handle.set_background(true);
        self.others.push(Server {
            profile,
            store: handle.store.clone(),
            engine: handle,
            connection: Some(ConnectionState::Connecting),
            global: GlobalStats::default(),
            stats: None,
            watch: Default::default(),
            move_template: String::new(),
        });
        cx.notify();
    }

    /// Take the server in front out of the shell's fields.
    pub(super) fn take_active(&mut self) -> Option<Server> {
        let engine = self.engine.take()?;
        let profile = self.profile.take()?;
        Some(Server {
            profile,
            store: self.store.clone(),
            engine,
            connection: self.connection.take(),
            global: std::mem::take(&mut self.global),
            stats: self.stats.take(),
            watch: std::mem::take(&mut self.watch),
            move_template: std::mem::take(&mut self.move_template),
        })
    }

    /// Bring a background server to the front; the one in front goes to the background.
    pub fn switch_server(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(i) = self.others.iter().position(|s| s.profile.name == name) else {
            return;
        };
        let next = self.others.remove(i);
        if let Some(old) = self.take_active() {
            old.engine.set_background(true);
            self.others.push(old);
        }
        self.install(next, cx);
    }

    /// Put `server` in front: the table, inspector, toolbar and status bar follow it.
    fn install(&mut self, server: Server, cx: &mut Context<Self>) {
        let connected = server.connected();
        let paths = server.profile.local_paths();
        let loaded = !server.store.read().unwrap().is_empty();
        self.table.update(cx, |t, cx| {
            t.local_files = paths.any();
            t.phase = match (connected, loaded) {
                (false, _) => Phase::Disconnected,
                (true, true) => Phase::Ready,
                (true, false) => Phase::Loading,
            };
            t.set_store(server.store.clone(), cx);
        });
        self.detail.update(cx, |d, _| {
            d.set_store(server.store.clone());
            d.engine = Some(server.engine.clone());
            d.paths = paths;
            d.global = server.global.clone();
        });
        server.engine.set_background(false);
        self.store = server.store;
        self.engine = Some(server.engine);
        self.profile = Some(server.profile);
        self.connection = server.connection;
        self.global = server.global;
        self.stats = server.stats;
        self.incoming_seen = None;
        self.alt_reconcile = true;
        self.watch = server.watch;
        self.move_template = server.move_template;
        cx.notify();
    }

    /// An engine's event: the server in front handles it fully; another keeps only what
    /// the source list shows.
    pub(super) fn on_server_event(&mut self, name: &str, ev: Event, cx: &mut Context<Self>) {
        if let Event::Activity(sample) = ev {
            self.record_activity(name, sample, cx);
            return;
        }
        if self.rss_event(name, &ev, cx) || self.support_event(name, &ev, cx) {
            return;
        }
        if self.weekly_command(name, &ev) || self.watch_event(name, &ev, cx) {
            return;
        }
        if matches!(ev, Event::Stats(_)) {
            self.tick_extraction(name, cx);
            self.tick_weekly_rates(name);
            self.tick_disk_space(name, cx);
        }
        if self.profile.as_ref().is_some_and(|p| p.name == name) {
            self.on_engine_event(ev, cx);
            return;
        }
        let prefs = self.notify_prefs();
        let Some(s) = self.others.iter_mut().find(|s| s.profile.name == name) else {
            return;
        };
        // Background servers notify too (E25.6), in the server's name.
        let mut notes = Vec::new();
        match ev {
            Event::Connection(c) => {
                match &c {
                    ConnectionState::Connected(_) => {
                        s.watch.connected();
                        s.engine.send(blackbird_core::Action::ReadDaemon, vec![]);
                    }
                    ConnectionState::Reconnecting { error, .. } => {
                        notes.extend(s.watch.lost(&s.profile.name, error, &prefs));
                    }
                    _ => {}
                }
                s.connection = Some(c);
            }
            Event::Global(g) => s.global = g,
            Event::Stats(st) => s.stats = Some(st),
            Event::Daemon(d) => s.move_template = d.move_completed,
            Event::Delta(d) => {
                let store = s.store.read().unwrap();
                let (template, paths) = (s.move_template.clone(), s.profile.local_paths());
                let place = |dir: &str, label: &str, _: &str| {
                    let daemon = crate::notify::final_dir(dir, label, &template);
                    crate::notify::Location {
                        local: paths.to_local(&daemon),
                        daemon,
                    }
                };
                let server = s.profile.name.clone();
                notes.extend(
                    s.watch
                        .delta(&store, &d, &prefs, &place)
                        .into_iter()
                        .map(|mut n| {
                            n.title = format!("{} · {server}", n.title);
                            n
                        }),
                );
            }
            _ => return,
        }
        self.deliver(notes);
        cx.notify();
    }

    /// The Servers section, in the order the servers were first connected, so rows don't
    /// move when the one in front changes.
    pub(super) fn server_rows(&self) -> Vec<ServerRow> {
        let mut rows = Vec::new();
        if let Some(p) = &self.profile {
            rows.push(ServerRow {
                name: p.name.clone(),
                active: true,
                connected: matches!(self.connection, Some(ConnectionState::Connected(_))),
                torrents: self.store.read().unwrap().len(),
            });
        }
        for s in &self.others {
            rows.push(ServerRow {
                name: s.profile.name.clone(),
                active: false,
                connected: s.connected(),
                torrents: s.store.read().unwrap().len(),
            });
        }
        let rank = |name: &str| {
            self.server_order
                .iter()
                .position(|n| n == name)
                .unwrap_or(usize::MAX)
        };
        rows.sort_by_key(|r| rank(&r.name));
        rows
    }
}
