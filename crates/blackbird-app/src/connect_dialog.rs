//! The Connect sheet (plan E1.6 and E3.1, frame 2c in E25.3): a name, a transport picked
//! with a segmented control (SCGI over SSH, SCGI/TCP, Unix socket, HTTP XML-RPC) and its
//! fields, then Connect at launch, Save credentials in the keyring and remote-to-local path
//! mappings. Test connection reports the transport, versions and latency, or the error. On
//! first run it lists local sockets, and with no rtorrent running and Blackbird's bundled
//! one installed it offers to start that one (E35.4, ADR-0014).

use std::path::PathBuf;

use blackbird_core::managed::{self, Managed};
use blackbird_core::profile::{KeyringStore, PathMap};
use blackbird_core::{
    Config, ConnectError, ConnectionReport, Profile, SecretStore, detect_sockets, test_connection,
};
use gpui::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, IntoElement,
    MouseButton, MouseDownEvent, ParentElement, Render, SharedString, Styled, Subscription, Window,
    div, prelude::*, px,
};
use mkit::context_menu::{ContextMenu, ItemSelected, MenuItem};
use mkit::text_field::TextField;
use rtorrent_rpc::Endpoint;
use rtorrent_rpc::ssh::AgentKey;

use crate::actions::{FocusNext, FocusPrevious};
use crate::prompt::{CONTEXT, Cancel, Submit};
use crate::theme::{Palette, palette};
use crate::ui::{
    ButtonKind, FocusOrder, checkbox, dialog_button, focus_ring, icon, mono, tab_stop,
};

pub enum DialogEvent {
    Connect(Profile, Option<String>),
    Cancel,
}

/// How the app reaches rtorrent (frame 2c's segmented control).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    Ssh,
    Tcp,
    Unix,
    Http,
}

impl Transport {
    pub const ALL: [Transport; 4] = [
        Transport::Ssh,
        Transport::Tcp,
        Transport::Unix,
        Transport::Http,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Transport::Ssh => "SCGI over SSH",
            Transport::Tcp => "SCGI / TCP",
            Transport::Unix => "Unix socket",
            Transport::Http => "HTTP XML-RPC",
        }
    }

    fn id(self) -> &'static str {
        match self {
            Transport::Ssh => "t-ssh",
            Transport::Tcp => "t-tcp",
            Transport::Unix => "t-unix",
            Transport::Http => "t-http",
        }
    }
}

enum TestState {
    Idle,
    Running,
    /// Starting Blackbird's own rtorrent.
    Starting,
    Ok(Transport, ConnectionReport),
    Failed(String),
    /// HTTPS with an untrusted certificate: offer to pin this fingerprint.
    Untrusted(String),
}

/// One remote-to-local mapping's two fields.
struct MapRow {
    remote: Entity<TextField>,
    local: Entity<TextField>,
}

pub struct ConnectDialog {
    name: Entity<TextField>,
    transport: Transport,
    /// SSH: `user@host`, port, remote socket.
    ssh_host: Entity<TextField>,
    ssh_port: Entity<TextField>,
    ssh_socket: Entity<TextField>,
    /// The agent key to use; `None` lets ssh choose (its config and agent).
    ssh_key: Option<String>,
    agent_keys: Vec<AgentKey>,
    /// SCGI/TCP: host and port.
    tcp_host: Entity<TextField>,
    tcp_port: Entity<TextField>,
    /// Unix socket path.
    socket: Entity<TextField>,
    /// HTTP(S): URL, user, password.
    http_url: Entity<TextField>,
    user: Entity<TextField>,
    password: Entity<TextField>,
    connect_at_launch: bool,
    save_credentials: bool,
    map_paths: bool,
    maps: Vec<MapRow>,
    /// What the profile being edited had that the sheet doesn't show.
    existing: Option<Profile>,
    sockets: Vec<PathBuf>,
    /// Blackbird's bundled rtorrent, offered when no rtorrent answers on this machine.
    managed: Option<Managed>,
    fingerprint: Option<String>,
    test: TestState,
    config_path: PathBuf,
    can_cancel: bool,
    menu: Option<(Entity<ContextMenu>, Subscription)>,
    focus: FocusHandle,
    keys: FocusOrder,
}

impl EventEmitter<DialogEvent> for ConnectDialog {}

impl Focusable for ConnectDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn field(cx: &mut App, placeholder: &str, value: Option<String>) -> Entity<TextField> {
    let placeholder = placeholder.to_owned();
    cx.new(|cx| {
        let mut f = TextField::new(cx).with_placeholder(placeholder);
        if let Some(v) = value {
            f.set_value(v, cx);
        }
        f
    })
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
        let endpoint = existing.as_ref().and_then(|p| p.endpoint().ok());
        // Pre-fill from the profile being edited, else from the first local socket.
        let (mut transport, mut ssh_host, mut ssh_port, mut ssh_socket) =
            (Transport::Unix, None, None, None);
        let (mut tcp_host, mut tcp_port, mut socket, mut http_url) = (None, None, None, None);
        match &endpoint {
            Some(Endpoint::Ssh(u)) => {
                transport = Transport::Ssh;
                ssh_host = Some(u.destination());
                ssh_port = u.port.map(|p| p.to_string());
                ssh_socket = Some(u.socket.clone());
            }
            Some(Endpoint::Tcp(a)) => {
                transport = Transport::Tcp;
                if let Some((h, p)) = a.rsplit_once(':') {
                    tcp_host = Some(h.trim_matches(['[', ']']).to_owned());
                    tcp_port = Some(p.to_owned());
                }
            }
            Some(Endpoint::Http(_)) => {
                transport = Transport::Http;
                http_url = existing.as_ref().map(|p| p.url.clone());
            }
            Some(Endpoint::Unix(p)) => socket = Some(p.display().to_string()),
            None => socket = sockets.first().map(|s| s.display().to_string()),
        }
        let name = field(cx, "seedbox", existing.as_ref().map(|p| p.name.clone()));
        let user = field(
            cx,
            "optional",
            existing.as_ref().and_then(|p| p.user.clone()),
        );
        let password = cx.new(|cx| {
            TextField::new(cx)
                .with_placeholder("kept in the system keyring")
                .secure(true)
        });
        let maps: Vec<MapRow> = existing
            .as_ref()
            .map(|p| p.path_map.clone())
            .unwrap_or_default()
            .into_iter()
            .map(|m| MapRow {
                remote: field(cx, "/mnt/data", Some(m.remote)),
                local: field(cx, "/Volumes/data", Some(m.local)),
            })
            .collect();
        let focus = cx.focus_handle();
        window.focus(&name.focus_handle(cx), cx);
        ConnectDialog {
            name,
            transport,
            ssh_host: field(cx, "user@seedbox.local", ssh_host),
            ssh_port: field(cx, "22", ssh_port),
            ssh_socket: field(cx, "/home/user/.rtorrent/rpc.socket", ssh_socket),
            ssh_key: existing.as_ref().and_then(|p| p.ssh_key.clone()),
            agent_keys: rtorrent_rpc::ssh::agent_keys(),
            tcp_host: field(cx, "seedbox.local", tcp_host),
            tcp_port: field(cx, "5000", tcp_port),
            socket: field(cx, "/run/rtorrent/rpc.socket", socket),
            http_url: field(cx, "https://seedbox.local/RPC2", http_url),
            user,
            password,
            connect_at_launch: existing.as_ref().is_some_and(|p| p.connect_at_launch),
            save_credentials: true,
            map_paths: !maps.is_empty(),
            maps,
            fingerprint: existing.as_ref().and_then(|p| p.tls_fingerprint.clone()),
            can_cancel: existing.is_some(),
            existing,
            sockets,
            managed,
            test: TestState::Idle,
            config_path,
            menu: None,
            focus,
            keys: FocusOrder::default(),
        }
    }

    fn text(f: &Entity<TextField>, cx: &App) -> String {
        f.read(cx).text().trim().to_owned()
    }

    /// The address the fields describe.
    pub fn url(&self, cx: &App) -> String {
        match self.transport {
            Transport::Ssh => {
                let port = Self::text(&self.ssh_port, cx);
                let socket = Self::text(&self.ssh_socket, cx);
                let socket = if socket.starts_with('/') {
                    socket
                } else {
                    format!("/{socket}")
                };
                let port = match port.as_str() {
                    "" | "22" => String::new(),
                    p => format!(":{p}"),
                };
                format!("ssh://{}{port}{socket}", Self::text(&self.ssh_host, cx))
            }
            Transport::Tcp => {
                let host = Self::text(&self.tcp_host, cx);
                let host = if host.contains(':') {
                    format!("[{host}]")
                } else {
                    host
                };
                format!("scgi://{host}:{}", Self::text(&self.tcp_port, cx))
            }
            Transport::Unix => format!("unix://{}", Self::text(&self.socket, cx)),
            Transport::Http => Self::text(&self.http_url, cx),
        }
    }

    pub fn profile(&self, cx: &App) -> Profile {
        let url = self.url(cx);
        let endpoint = url.parse::<Endpoint>();
        let fallback = match &endpoint {
            Ok(Endpoint::Unix(_)) => "local".to_owned(),
            Ok(Endpoint::Tcp(a)) => a.split(':').next().unwrap_or("rtorrent").to_owned(),
            Ok(Endpoint::Http(u)) => u.host.clone(),
            Ok(Endpoint::Ssh(u)) => u.host.clone(),
            Err(_) => "rtorrent".to_owned(),
        };
        let name = Some(Self::text(&self.name, cx))
            .filter(|n| !n.is_empty())
            .unwrap_or(fallback);
        let http = self.transport == Transport::Http;
        let user = Some(Self::text(&self.user, cx)).filter(|u| http && !u.is_empty());
        let local = match self.transport {
            Transport::Unix => true,
            Transport::Ssh => false,
            Transport::Tcp | Transport::Http => {
                url.contains("127.0.0.1") || url.contains("localhost")
            }
        };
        let path_map = if self.map_paths {
            self.maps
                .iter()
                .map(|m| PathMap {
                    remote: Self::text(&m.remote, cx),
                    local: Self::text(&m.local, cx),
                })
                .filter(|m| !m.remote.is_empty() && !m.local.is_empty())
                .collect()
        } else {
            Vec::new()
        };
        // Settings the sheet doesn't show stay as they were (protocol, download roots).
        let base = self
            .existing
            .clone()
            .unwrap_or_else(|| Profile::new("", ""));
        Profile {
            name,
            url,
            user,
            local_filesystem: local,
            tls_fingerprint: if http { self.fingerprint.clone() } else { None },
            connect_at_launch: self.connect_at_launch,
            ssh_key: if self.transport == Transport::Ssh {
                self.ssh_key.clone()
            } else {
                None
            },
            path_map,
            ..base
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
                        this.transport = Transport::Unix;
                        this.socket
                            .update(cx, |f, cx| f.set_value(socket.display().to_string(), cx));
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
        if self.transport != Transport::Http {
            return None;
        }
        Some(self.password.read(cx).text().to_owned()).filter(|p| !p.is_empty())
    }

    pub fn run_test(&mut self, cx: &mut Context<Self>) {
        let profile = self.profile(cx);
        let password = self.password(cx);
        let transport = self.transport;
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
                    (Ok(r), _) => TestState::Ok(transport, r),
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
        // An empty password field keeps the one already in the keyring.
        let password = self.password(cx).or_else(|| {
            profile
                .user
                .as_ref()
                .and_then(|_| KeyringStore.get(&profile.name).ok().flatten())
        });
        let mut config = Config::load(&self.config_path).unwrap_or_default();
        // A renamed profile replaces the one being edited.
        if let Some(old) = &self.existing
            && old.name != profile.name
        {
            config.remove(&old.name);
        }
        config.upsert(profile.clone());
        config.default_profile = Some(profile.name.clone());
        if let Err(e) = config.save(&self.config_path) {
            self.test = TestState::Failed(format!("Could not save the profile: {e}"));
            cx.notify();
            return;
        }
        if self.save_credentials
            && let (Some(_), Some(pw)) = (&profile.user, &password)
            && let Err(e) = KeyringStore.set(&profile.name, pw)
        {
            // Still connect; the password just won't be remembered.
            tracing::warn!("{e}");
        }
        cx.emit(DialogEvent::Connect(profile, password));
    }

    /// Type into a field by name (tests).
    #[doc(hidden)]
    pub fn fill(&mut self, field: &str, value: &str, cx: &mut Context<Self>) {
        let f = match field {
            "name" => self.name.clone(),
            "ssh-host" => self.ssh_host.clone(),
            "ssh-port" => self.ssh_port.clone(),
            "ssh-socket" => self.ssh_socket.clone(),
            "tcp-host" => self.tcp_host.clone(),
            "tcp-port" => self.tcp_port.clone(),
            "socket" => self.socket.clone(),
            "http-url" => self.http_url.clone(),
            "user" => self.user.clone(),
            f if f.starts_with("map-remote-") || f.starts_with("map-local-") => {
                let i: usize = f
                    .rsplit('-')
                    .next()
                    .and_then(|i| i.parse().ok())
                    .unwrap_or(0);
                let Some(m) = self.maps.get(i) else { return };
                if f.starts_with("map-remote-") {
                    m.remote.clone()
                } else {
                    m.local.clone()
                }
            }
            _ => return,
        };
        f.update(cx, |f, cx| f.set_value(value.to_owned(), cx));
    }

    /// Offer Cancel (adding a server while connected to another).
    pub fn allow_cancel(&mut self, yes: bool) {
        self.can_cancel = yes;
    }

    pub fn set_transport(&mut self, t: Transport, cx: &mut Context<Self>) {
        self.transport = t;
        self.test = TestState::Idle;
        cx.notify();
    }

    /// The key picker's menu: ssh's own choice, then each agent key.
    fn key_menu(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let mut items = vec![
            MenuItem::new("key:", "From ~/.ssh/config and the agent")
                .checked(self.ssh_key.is_none()),
        ];
        for (i, k) in self.agent_keys.iter().enumerate() {
            items.push(
                MenuItem::new(format!("key:{i}"), format!("{} (from agent)", k.label))
                    .checked(self.ssh_key.as_deref() == Some(k.line.as_str())),
            );
        }
        if self.agent_keys.is_empty() {
            items.push(MenuItem::new("none", "The agent holds no keys (ssh-add)").disabled(true));
        }
        let menu = cx.new(|_| ContextMenu::controlled(items, true).anchor_at(ev.position));
        let sub = cx.subscribe_in(&menu, window, |this, _, ev: &ItemSelected, _, cx| {
            if let Some(i) = ev.0.strip_prefix("key:") {
                this.ssh_key = i
                    .parse::<usize>()
                    .ok()
                    .and_then(|i| this.agent_keys.get(i))
                    .map(|k| k.line.clone());
            }
            this.menu = None;
            cx.notify();
        });
        self.menu = Some((menu, sub));
        cx.notify();
    }

    fn key_label(&self) -> String {
        match &self.ssh_key {
            None => "From ~/.ssh/config and the agent".into(),
            Some(line) => self
                .agent_keys
                .iter()
                .find(|k| &k.line == line)
                .map(|k| format!("{} (from agent)", k.label))
                .unwrap_or_else(|| {
                    let mut parts = line.splitn(3, ' ');
                    let kind = parts.next().unwrap_or("key");
                    let comment = parts.nth(1).unwrap_or("").trim();
                    format!("{comment} ({kind}, not in the agent now)")
                }),
        }
    }

    /// The result line under the fields.
    fn result(&self, p: &Palette) -> Option<gpui::AnyElement> {
        let line = |color: gpui::Hsla, text: String| {
            div()
                .id("connect-result")
                .debug_selector(|| "connect-result".into())
                .px(px(12.))
                .py(px(8.))
                .rounded(px(6.))
                .border_1()
                .border_color(color.opacity(0.4))
                .bg(color.opacity(0.08))
                .text_color(color)
                .text_size(px(12.))
                .child(text)
                .into_any_element()
        };
        match &self.test {
            TestState::Idle | TestState::Untrusted(_) => None,
            TestState::Running => Some(line(p.text_muted, "Testing…".into())),
            TestState::Starting => Some(line(p.text_muted, "Starting rtorrent…".into())),
            TestState::Ok(t, r) => Some(line(p.success, connected_line(*t, r))),
            TestState::Failed(e) => Some(line(p.danger, e.clone())),
        }
    }
}

/// Frame 2c's success line: "✓ Connected via ssh tunnel · rtorrent 0.15.7 / libtorrent
/// 0.15.7 · 18 ms".
pub fn connected_line(t: Transport, r: &ConnectionReport) -> String {
    let via = match t {
        Transport::Ssh => "via ssh tunnel",
        Transport::Tcp => "over SCGI/TCP",
        Transport::Unix => "over the Unix socket",
        Transport::Http => "over HTTP",
    };
    let ms = r.latency.as_secs_f64() * 1e3;
    let mut s = format!(
        "✓ Connected {via} · rtorrent {} / libtorrent {} · {} ms · {} torrents",
        r.client_version,
        r.library_version,
        if ms < 10. {
            format!("{ms:.1}")
        } else {
            format!("{ms:.0}")
        },
        r.torrents
    );
    if let Some(w) = &r.warning {
        s.push_str(&format!(". {w}"));
    }
    s
}

impl Render for ConnectDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        // Tab order (E11.3): name, transport, its fields, toggles, then the buttons.
        self.keys.begin();
        self.keys.push(self.name.focus_handle(cx));
        let seg_h: Vec<FocusHandle> = Transport::ALL
            .iter()
            .map(|t| self.keys.handle(t.id(), cx))
            .collect();
        let socket_h: Vec<FocusHandle> = if self.transport == Transport::Unix {
            (0..self.sockets.len())
                .map(|i| self.keys.handle(format!("socket-{i}"), cx))
                .collect()
        } else {
            Vec::new()
        };
        let start_h = (self.transport == Transport::Unix && self.managed.is_some())
            .then(|| self.keys.handle("start-managed", cx));
        let fields: Vec<Entity<TextField>> = match self.transport {
            Transport::Ssh => vec![
                self.ssh_host.clone(),
                self.ssh_port.clone(),
                self.ssh_socket.clone(),
            ],
            Transport::Tcp => vec![self.tcp_host.clone(), self.tcp_port.clone()],
            Transport::Unix => vec![self.socket.clone()],
            Transport::Http => vec![
                self.http_url.clone(),
                self.user.clone(),
                self.password.clone(),
            ],
        };
        for f in &fields {
            self.keys.push(f.focus_handle(cx));
        }
        let key_h = (self.transport == Transport::Ssh).then(|| self.keys.handle("ssh-key", cx));
        let launch_h = self.keys.handle("launch", cx);
        let creds_h = self.keys.handle("creds", cx);
        let map_h = self.keys.handle("map", cx);
        if self.map_paths {
            for m in &self.maps {
                self.keys.push(m.remote.focus_handle(cx));
                self.keys.push(m.local.focus_handle(cx));
            }
        }
        let add_map_h = self.map_paths.then(|| self.keys.handle("add-map", cx));
        let trust_h =
            matches!(self.test, TestState::Untrusted(_)).then(|| self.keys.handle("trust", cx));
        let test_h = self.keys.handle("test", cx);
        let cancel_h = self.can_cancel.then(|| self.keys.handle("cancel", cx));
        let connect_h = self.keys.handle("connect", cx);

        // A labelled row: the label right-aligned in a 110 px column, as in frame 2c.
        let row = |label: &'static str, content: gpui::AnyElement| {
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .child(
                    div()
                        .w(px(110.))
                        .flex_none()
                        .flex()
                        .justify_end()
                        .text_color(p.text_muted)
                        .child(label),
                )
                .child(div().flex_1().min_w_0().child(content))
        };
        let indent = |content: gpui::AnyElement| {
            div()
                .flex()
                .gap(px(12.))
                .child(div().w(px(110.)).flex_none())
                .child(div().flex_1().min_w_0().child(content))
        };

        let mut seg = div()
            .flex()
            .gap(px(2.))
            .p(px(2.))
            .rounded(px(7.))
            .border_1()
            .border_color(p.border)
            .bg(p.background);
        for (k, t) in Transport::ALL.into_iter().enumerate() {
            let on = self.transport == t;
            let hover = p.control_hover;
            let id = t.id();
            seg = seg.child(focus_ring(
                div()
                    .id(id)
                    .debug_selector(move || id.into())
                    .flex_1()
                    .h(px(26.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(5.))
                    .text_size(px(12.))
                    .cursor_pointer()
                    .when(on, |d| {
                        d.bg(p.control_hover)
                            .text_color(p.text)
                            .font_weight(FontWeight::MEDIUM)
                    })
                    .when(!on, move |d| {
                        d.text_color(p.text_muted).hover(move |s| s.bg(hover))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.set_transport(t, cx)))
                    .child(t.label()),
                &seg_h[k],
                &p,
            ));
        }

        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(row("Name", self.name.clone().into_any_element()))
            .child(row("Transport", seg.into_any_element()));
        match self.transport {
            Transport::Ssh => {
                let hover = p.control_hover;
                body = body
                    .child(row(
                        "SSH host",
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(div().flex_1().child(self.ssh_host.clone()))
                            .child(div().w(px(90.)).child(self.ssh_port.clone()))
                            .into_any_element(),
                    ))
                    .child(row(
                        "Remote socket",
                        self.ssh_socket.clone().into_any_element(),
                    ))
                    .child(row(
                        "Key",
                        tab_stop(
                            div()
                                .id("ssh-key")
                                .debug_selector(|| "ssh-key".into())
                                .h(px(28.))
                                .px(px(10.))
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .rounded(px(6.))
                                .border_1()
                                .border_color(p.input_border)
                                .bg(p.background)
                                .cursor_pointer()
                                .hover(move |s| s.bg(hover))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                                        this.key_menu(ev, window, cx)
                                    }),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(self.key_label()),
                                )
                                .child(icon("chevron-down", 12., p.text_muted)),
                            key_h.as_ref(),
                            &p,
                        )
                        .into_any_element(),
                    ));
            }
            Transport::Tcp => {
                body = body.child(row(
                    "Host",
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(div().flex_1().child(self.tcp_host.clone()))
                        .child(div().w(px(90.)).child(self.tcp_port.clone()))
                        .into_any_element(),
                ));
            }
            Transport::Unix => {
                body = body.child(row("Socket", self.socket.clone().into_any_element()));
                if !self.sockets.is_empty() {
                    let mut found = div().flex().flex_col().gap(px(2.)).child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.text_muted)
                            .child("Found on this machine"),
                    );
                    for (i, s) in self.sockets.iter().enumerate() {
                        let path = s.display().to_string();
                        let hover = p.control_hover;
                        let set = path.clone();
                        found = found.child(
                            focus_ring(mono(div()).id(("socket", i)), &socket_h[i], &p)
                                .px(px(8.))
                                .py(px(3.))
                                .rounded(px(4.))
                                .text_size(px(11.))
                                .cursor_pointer()
                                .hover(move |st| st.bg(hover))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.socket.update(cx, |f, cx| f.set_value(set.clone(), cx));
                                    cx.notify();
                                }))
                                .child(path),
                        );
                    }
                    body = body.child(indent(found.into_any_element()));
                }
                if let Some(m) = &self.managed {
                    let starting = matches!(self.test, TestState::Starting);
                    body = body.child(indent(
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
                                    tab_stop(
                                        dialog_button(
                                            "start-managed",
                                            "Start Blackbird's rtorrent",
                                            if starting { ButtonKind::Secondary } else { ButtonKind::Primary },
                                            &p,
                                        ),
                                        start_h.as_ref(),
                                        &p,
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| this.start_managed(cx))),
                                ),
                            )
                            .into_any_element(),
                    ));
                }
            }
            Transport::Http => {
                body = body
                    .child(row("URL", self.http_url.clone().into_any_element()))
                    .child(row("User", self.user.clone().into_any_element()))
                    .child(row("Password", self.password.clone().into_any_element()));
            }
        }

        // The toggles.
        let toggle = |id: &'static str,
                      on: bool,
                      text: SharedString,
                      handle: &FocusHandle,
                      f: fn(&mut Self)| {
            focus_ring(
                div()
                    .id(id)
                    .debug_selector(move || id.into())
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        f(this);
                        cx.notify();
                    }))
                    .child(checkbox(SharedString::from(format!("{id}-box")), on, &p))
                    .child(text),
                handle,
                &p,
            )
        };
        let mut toggles = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .pt(px(4.))
            .child(toggle(
                "launch",
                self.connect_at_launch,
                "Connect at launch".into(),
                &launch_h,
                |this| this.connect_at_launch = !this.connect_at_launch,
            ))
            .child(toggle(
                "creds",
                self.save_credentials,
                "Save credentials in the keyring".into(),
                &creds_h,
                |this| this.save_credentials = !this.save_credentials,
            ))
            .child(toggle(
                "map",
                self.map_paths,
                "Map remote paths to a local mount".into(),
                &map_h,
                |this| this.map_paths = !this.map_paths,
            ));
        if self.map_paths {
            let mut rows = div().flex().flex_col().gap(px(6.)).pl(px(22.));
            for (i, m) in self.maps.iter().enumerate() {
                rows = rows.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(div().flex_1().child(m.remote.clone()))
                        .child(icon("chevron-right", 12., p.text_muted))
                        .child(div().flex_1().child(m.local.clone()))
                        .child(
                            div()
                                .id(("map-remove", i))
                                .debug_selector(move || format!("map-remove-{i}"))
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if i < this.maps.len() {
                                        this.maps.remove(i);
                                    }
                                    cx.notify();
                                }))
                                .child(icon("x", 12., p.text_muted)),
                        ),
                );
            }
            rows = rows
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(p.text_muted)
                        .child("A folder as rtorrent sees it, and where it is mounted here. Open folder, Show in folder and deleting to the trash then work on its torrents."),
                )
                .child(
                    div().flex().child(
                        tab_stop(
                            dialog_button("add-map", "Add mapping", ButtonKind::Secondary, &p),
                            add_map_h.as_ref(),
                            &p,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            let remote = field(cx, "/mnt/data", None);
                            let local = field(cx, "/Volumes/data", None);
                            this.maps.push(MapRow { remote, local });
                            cx.notify();
                        })),
                    ),
                );
            toggles = toggles.child(rows);
        }
        body = body.child(indent(toggles.into_any_element()));
        if let Some(r) = self.result(&p) {
            body = body.child(indent(r));
        }
        if let TestState::Untrusted(fp) = &self.test {
            let fp2 = fp.clone();
            body = body.child(indent(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(div().text_color(p.warning).child("The server's certificate isn't trusted by this system. Trust it only if this fingerprint matches the server's:"))
                    .child(mono(div()).text_size(px(11.)).text_color(p.text).child(fp.clone()))
                    .child(div().flex().child(
                        tab_stop(dialog_button("trust", "Trust this certificate", ButtonKind::Secondary, &p), trust_h.as_ref(), &p)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.fingerprint = Some(fp2.clone());
                                this.run_test(cx);
                            })),
                    ))
                    .into_any_element(),
            ));
        }

        let title: SharedString = if self.can_cancel {
            "Connect to an rTorrent server".into()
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
                    .debug_selector(|| "connect-dialog".into())
                    .w(px(600.))
                    .max_h(px(720.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .rounded(px(10.))
                    .bg(p.hover)
                    .shadow_lg()
                    .border_1()
                    .border_color(p.border)
                    .text_color(p.text)
                    .text_size(px(12.))
                    .child(
                        div()
                            .px(px(20.))
                            .pt(px(20.))
                            .pb(px(14.))
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child(title))
                            .child(div().text_color(p.text_muted).child("The desktop app talks to rtorrent's RPC directly, no web server needed.")),
                    )
                    .child(div().px(px(20.)).pb(px(18.)).child(body))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .px(px(20.))
                            .py(px(12.))
                            .border_t_1()
                            .border_color(p.border)
                            .bg(p.surface)
                            .rounded_b(px(10.))
                            .child(focus_ring(dialog_button("test", "Test connection", ButtonKind::Secondary, &p), &test_h, &p).on_click(cx.listener(|this, _, _, cx| this.run_test(cx))))
                            .child(div().flex_1())
                            .when(self.can_cancel, |d| {
                                d.child(tab_stop(dialog_button("cancel", "Cancel", ButtonKind::Secondary, &p), cancel_h.as_ref(), &p).on_click(cx.listener(|_, _, _, cx| cx.emit(DialogEvent::Cancel))))
                            })
                            .child(focus_ring(dialog_button("connect", "Connect", ButtonKind::Primary, &p), &connect_h, &p).on_click(cx.listener(|this, _, _, cx| this.save(cx)))),
                    ),
            )
            .children(self.menu.as_ref().map(|(m, _)| m.clone()))
    }
}
