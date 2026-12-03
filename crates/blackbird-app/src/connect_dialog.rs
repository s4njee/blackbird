//! The connection dialog (plan E1.6, moved to E3.1): shown on first run and from the status
//! bar. Detects local sockets, tests the connection, offers to trust a self-signed HTTPS
//! certificate, and saves the profile (password in the OS keyring). With no rtorrent running
//! and Blackbird's bundled one installed, it offers to start that one (E35.4, ADR-0014).

use std::path::PathBuf;

use blackbird_core::managed::{self, Managed};
use blackbird_core::profile::KeyringStore;
use blackbird_core::{
    Config, ConnectError, ConnectionReport, Profile, SecretStore, detect_sockets, test_connection,
};
use gpui::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, IntoElement,
    ParentElement, Render, SharedString, Styled, Window, div, prelude::*, px,
};
use mkit::text_field::TextField;
use rtorrent_rpc::Endpoint;

use crate::actions::{FocusNext, FocusPrevious};
use crate::prompt::{CONTEXT, Cancel, Submit};
use crate::theme::palette;
use crate::ui::{FocusOrder, focus_ring, mono, tab_stop};

pub enum DialogEvent {
    Connect(Profile, Option<String>),
    Cancel,
}

enum TestState {
    Idle,
    Running,
    /// Starting Blackbird's own rtorrent.
    Starting,
    Ok(ConnectionReport),
    Failed(String),
    /// HTTPS with an untrusted certificate: offer to pin this fingerprint.
    Untrusted(String),
}

pub struct ConnectDialog {
    url: Entity<TextField>,
    user: Entity<TextField>,
    password: Entity<TextField>,
    sockets: Vec<PathBuf>,
    /// Blackbird's bundled rtorrent, offered when no rtorrent answers on this machine.
    managed: Option<Managed>,
    fingerprint: Option<String>,
    test: TestState,
    config_path: PathBuf,
    can_cancel: bool,
    focus: FocusHandle,
    keys: FocusOrder,
}

impl EventEmitter<DialogEvent> for ConnectDialog {}

impl Focusable for ConnectDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl ConnectDialog {
    pub fn new(
        existing: Option<Profile>,
        config_path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let sockets = detect_sockets();
        let managed = sockets
            .is_empty()
            .then(managed::find_binary)
            .flatten()
            .and_then(Managed::default_with);
        let default_url = existing
            .as_ref()
            .map(|p| p.url.clone())
            .or_else(|| sockets.first().map(|s| format!("unix://{}", s.display())))
            .unwrap_or_default();
        let url = cx.new(|cx| {
            let mut f = TextField::new(cx).with_placeholder("unix:///run/rtorrent/rpc.socket");
            f.set_value(default_url, cx);
            f
        });
        let user = cx.new(|cx| {
            let mut f = TextField::new(cx).with_placeholder("optional");
            if let Some(u) = existing.as_ref().and_then(|p| p.user.clone()) {
                f.set_value(u, cx);
            }
            f
        });
        let password = cx.new(|cx| {
            TextField::new(cx)
                .with_placeholder("stored in the system keyring")
                .secure(true)
        });
        let focus = cx.focus_handle();
        window.focus(&url.focus_handle(cx), cx);
        ConnectDialog {
            url,
            user,
            password,
            sockets,
            managed,
            fingerprint: existing.as_ref().and_then(|p| p.tls_fingerprint.clone()),
            test: TestState::Idle,
            config_path,
            can_cancel: existing.is_some(),
            focus,
            keys: FocusOrder::default(),
        }
    }

    fn profile(&self, cx: &App) -> Profile {
        let url = self.url.read(cx).text().trim().to_owned();
        let user = Some(self.user.read(cx).text().trim().to_owned()).filter(|u| !u.is_empty());
        let local = url.starts_with("unix://")
            || url.starts_with('/')
            || url.contains("127.0.0.1")
            || url.contains("localhost");
        let name = match url.parse::<Endpoint>() {
            Ok(Endpoint::Unix(_)) => "local".to_owned(),
            Ok(Endpoint::Tcp(a)) => a.split(':').next().unwrap_or("rtorrent").to_owned(),
            Ok(Endpoint::Http(u)) => u.host,
            Ok(Endpoint::Ssh(u)) => u.host,
            Err(_) => "rtorrent".to_owned(),
        };
        Profile {
            user,
            local_filesystem: local,
            tls_fingerprint: self.fingerprint.clone(),
            ..Profile::new(name, url)
        }
    }

    /// Starts the bundled rtorrent, then tests the connection to it.
    fn start_managed(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.managed.clone() else {
            return;
        };
        self.test = TestState::Starting;
        cx.notify();
        let task = cx.background_spawn(async move {
            m.start(std::time::Duration::from_secs(15))
                .map(|_| m.socket())
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(socket) => {
                        this.managed = None;
                        this.sockets = detect_sockets();
                        let url = format!("unix://{}", socket.display());
                        this.url.update(cx, |f, cx| f.set_value(url, cx));
                        this.run_test(cx);
                    }
                    Err(e) => {
                        this.test = TestState::Failed(format!("Couldn't start rtorrent: {e}"))
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn password(&self, cx: &App) -> Option<String> {
        Some(self.password.read(cx).text().to_owned()).filter(|p| !p.is_empty())
    }

    fn run_test(&mut self, cx: &mut Context<Self>) {
        let profile = self.profile(cx);
        let password = self.password(cx);
        self.test = TestState::Running;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = test_connection(&profile, password.as_deref()).await;
            let untrusted = match (&result, profile.endpoint()) {
                (Err(ConnectError::Tls(_)), Ok(Endpoint::Http(u)))
                    if u.tls && profile.tls_fingerprint.is_none() =>
                {
                    rtorrent_rpc::tls::probe_fingerprint(&u.host, u.port)
                        .await
                        .ok()
                        .map(|f| f.to_string())
                }
                _ => None,
            };
            let _ = this.update(cx, |this, cx| {
                this.test = match (result, untrusted) {
                    (Ok(r), _) => TestState::Ok(r),
                    (Err(_), Some(fp)) => TestState::Untrusted(fp),
                    (Err(e), None) => TestState::Failed(e.to_string()),
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let profile = self.profile(cx);
        if let Err(e) = profile.endpoint() {
            self.test = TestState::Failed(e.to_string());
            cx.notify();
            return;
        }
        let password = self.password(cx);
        let mut config = Config::load(&self.config_path).unwrap_or_default();
        config.upsert(profile.clone());
        config.default_profile = Some(profile.name.clone());
        if let Err(e) = config.save(&self.config_path) {
            self.test = TestState::Failed(format!("Could not save the profile: {e}"));
            cx.notify();
            return;
        }
        if let (Some(_), Some(pw)) = (&profile.user, &password)
            && let Err(e) = KeyringStore.set(&profile.name, pw)
        {
            // Still connect; the password just won't be remembered.
            tracing::warn!("{e}");
        }
        cx.emit(DialogEvent::Connect(profile, password));
    }
}

impl Render for ConnectDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        // Tab order (E11.3): detected sockets, the fields, then the buttons.
        self.keys.begin();
        let socket_h: Vec<FocusHandle> = (0..self.sockets.len())
            .map(|i| self.keys.handle(format!("socket-{i}"), cx))
            .collect();
        let start_h = self
            .managed
            .is_some()
            .then(|| self.keys.handle("start-managed", cx));
        self.keys.push(self.url.focus_handle(cx));
        self.keys.push(self.user.focus_handle(cx));
        self.keys.push(self.password.focus_handle(cx));
        let trust_h =
            matches!(self.test, TestState::Untrusted(_)).then(|| self.keys.handle("trust", cx));
        let cancel_h = self.can_cancel.then(|| self.keys.handle("cancel", cx));
        let test_h = self.keys.handle("test", cx);
        let connect_h = self.keys.handle("connect", cx);
        let button = |id: &'static str, text: &'static str, primary: bool| {
            let hover = p.control_hover;
            div()
                .id(id)
                .h(px(32.))
                .px(px(14.))
                .flex()
                .items_center()
                .rounded(px(6.))
                .font_weight(FontWeight::MEDIUM)
                .cursor_pointer()
                .when(primary, |d| d.bg(p.accent_bright).text_color(p.background))
                .when(!primary, move |d| {
                    d.border_1()
                        .border_color(p.input_border)
                        .hover(move |s| s.bg(hover))
                })
                .child(text)
        };
        let result: Option<gpui::AnyElement> = match &self.test {
            TestState::Idle => None,
            TestState::Running => Some(
                div()
                    .text_color(p.text_muted)
                    .child("Testing…")
                    .into_any_element(),
            ),
            TestState::Starting => Some(
                div()
                    .text_color(p.text_muted)
                    .child("Starting rtorrent…")
                    .into_any_element(),
            ),
            TestState::Ok(r) => Some(
                div()
                    .text_color(p.success)
                    .child(format!(
                        "Connected: rtorrent {} over {:?}, {:.1} ms, {} torrents{}",
                        r.client_version,
                        r.protocol,
                        r.latency.as_secs_f64() * 1e3,
                        r.torrents,
                        r.warning
                            .as_ref()
                            .map(|w| format!(". {w}"))
                            .unwrap_or_default()
                    ))
                    .into_any_element(),
            ),
            TestState::Failed(e) => Some(
                div()
                    .text_color(p.danger)
                    .child(e.clone())
                    .into_any_element(),
            ),
            TestState::Untrusted(fp) => {
                let fp2 = fp.clone();
                Some(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(div().text_color(p.warning).child("The server's certificate isn't trusted by this system. Trust it only if this fingerprint matches the server's:"))
                        .child(mono(div()).text_size(px(11.)).text_color(p.text).child(fp.clone()))
                        .child(tab_stop(button("trust", "Trust this certificate", false), trust_h.as_ref(), &p).on_click(cx.listener(move |this, _, _, cx| {
                            this.fingerprint = Some(fp2.clone());
                            this.run_test(cx);
                        })))
                        .into_any_element(),
                )
            }
        };
        let mut sockets = div().flex().flex_col().gap(px(4.));
        if !self.sockets.is_empty() {
            sockets = sockets.child(
                div()
                    .text_size(px(11.))
                    .text_color(p.text_muted)
                    .child("Found on this machine"),
            );
            for (i, s) in self.sockets.iter().enumerate() {
                let url = format!("unix://{}", s.display());
                let hover = p.control_hover;
                let u2 = url.clone();
                sockets = sockets.child(
                    focus_ring(mono(div()).id(("socket", i)), &socket_h[i], &p)
                        .px(px(8.))
                        .py(px(4.))
                        .rounded(px(4.))
                        .text_size(px(11.))
                        .cursor_pointer()
                        .hover(move |st| st.bg(hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.url.update(cx, |f, cx| f.set_value(u2.clone(), cx));
                            cx.notify();
                        }))
                        .child(url),
                );
            }
        }
        if let Some(m) = &self.managed {
            let starting = matches!(self.test, TestState::Starting);
            sockets = sockets.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .p(px(10.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(p.border)
                    .child(div().text_color(p.text_muted).child(format!(
                        "No rtorrent is running on this machine. Blackbird can start its own, downloading to {} (port {}). It keeps running after you quit; `blackbird serve` takes it over if you install the web console.",
                        m.downloads.display(),
                        m.port
                    )))
                    .child(
                        div().flex().child(
                            tab_stop(button("start-managed", "Start Blackbird's rtorrent", !starting), start_h.as_ref(), &p)
                                .on_click(cx.listener(|this, _, _, cx| this.start_managed(cx))),
                        ),
                    ),
            );
        }
        let field = |name: &'static str, hint: &'static str, input: gpui::AnyElement| {
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .items_baseline()
                        .child(div().font_weight(FontWeight::MEDIUM).child(name))
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(p.text_muted)
                                .child(hint),
                        ),
                )
                .child(input)
        };
        let title: SharedString = if self.can_cancel {
            "Connection".into()
        } else {
            "Connect to rtorrent".into()
        };
        div()
            .id("connect-backdrop")
            .key_context(CONTEXT)
            .on_action(cx.listener(|this, _: &Submit, window, cx| {
                if this.keys.is_focused("cancel", window) {
                    cx.emit(DialogEvent::Cancel)
                } else if this.keys.is_focused("start-managed", window) {
                    this.start_managed(cx)
                } else if this.keys.is_focused("test", window) {
                    this.run_test(cx)
                } else {
                    this.save(cx)
                }
            }))
            .on_action(cx.listener(|this, _: &Cancel, _, cx| {
                if this.can_cancel {
                    cx.emit(DialogEvent::Cancel)
                }
            }))
            .on_action(cx.listener(|this, _: &FocusNext, window, cx| this.keys.cycle(false, window, cx)))
            .on_action(cx.listener(|this, _: &FocusPrevious, window, cx| this.keys.cycle(true, window, cx)))
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui::hsla(0., 0., 0., 0.45))
            .occlude()
            .child(
                div()
                    .id("connect-dialog")
                    .w(px(520.))
                    .max_h(px(640.))
                    .overflow_y_scroll()
                    .p(px(24.))
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .rounded(px(8.))
                    .bg(p.surface)
                    .border_1()
                    .border_color(p.border)
                    .text_color(p.text)
                    .text_size(px(13.))
                    .child(div().text_size(px(20.)).font_weight(FontWeight::SEMIBOLD).child(title))
                    .child(div().text_color(p.text_muted).child("Blackbird talks to an rtorrent 0.15 daemon over its SCGI socket, a TCP port, or an HTTPS front end."))
                    .child(sockets)
                    .child(field("Address", "unix:///path, scgi://host:port or https://host/RPC2", self.url.clone().into_any_element()))
                    .child(field("User", "HTTP(S) only", self.user.clone().into_any_element()))
                    .child(field("Password", "kept in the system keyring, never in the config file", self.password.clone().into_any_element()))
                    .children(result)
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.))
                            .when(self.can_cancel, |d| {
                                d.child(tab_stop(button("cancel", "Cancel", false), cancel_h.as_ref(), &p).on_click(cx.listener(|_, _, _, cx| cx.emit(DialogEvent::Cancel))))
                            })
                            .child(focus_ring(button("test", "Test connection", false), &test_h, &p).on_click(cx.listener(|this, _, _, cx| this.run_test(cx))))
                            .child(focus_ring(button("connect", "Save and connect", true), &connect_h, &p).on_click(cx.listener(|this, _, _, cx| this.save(cx)))),
                    ),
            )
    }
}
