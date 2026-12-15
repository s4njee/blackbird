//! The inspector (plan E7, restyled in E24.5): General, Files, Peers, Trackers and Log tabs
//! for the focused torrent, right of the table. Only the open tab is polled; switching tabs
//! shows what was cached, then refreshes.

mod files;
mod general;
mod log_tab;
mod mediainfo;
mod peers;
mod trackers;
pub mod tree;

use std::collections::HashSet;
use std::sync::{Arc, RwLock};

use blackbird_core::detail::GeneralDetail;
use blackbird_core::engine::{Detail, GlobalStats};
use blackbird_core::log::Level;
use blackbird_core::rows::{FileRow, PeerRow, TrackerRow};
use blackbird_core::{Action, DetailTab, EngineHandle, InfoHash, Store};
use gpui::{
    AnyElement, App, ClipboardItem, Context, Entity, EventEmitter, FocusHandle, Focusable,
    FontWeight, IntoElement, ParentElement, Pixels, Point, Render, ScrollHandle, SharedString,
    Styled, Subscription, UniformListScrollHandle, Window, div, prelude::*, px,
};
use mkit::context_menu::{ContextMenu, ItemSelected, MenuItem};

use crate::state::Tab;
use crate::theme::{Palette, palette};
use tree::FileTree;

pub enum DetailEvent {
    TabChanged(Tab),
    Dismiss,
    Toast(String, bool),
    Extract(InfoHash, Vec<usize>),
    /// "Add trackers…": the shell asks for URLs.
    AddTrackers,
    /// "Edit URL…" on a tracker: the shell asks for the new URL (E7.5).
    EditTracker {
        index: usize,
        tier: i64,
        url: String,
    },
}

/// Peers tab sort columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeerCol {
    Address,
    Client,
    Progress,
    Down,
    Up,
    Downloaded,
    Uploaded,
}

pub struct DetailPane {
    store: Arc<RwLock<Store>>,
    pub engine: Option<EngineHandle>,
    /// How the daemon's paths reach this machine (Open file, Show in folder; E25.3).
    pub paths: blackbird_core::profile::LocalPaths,
    pub global: GlobalStats,
    /// Peer countries, when the user configured a database (E7.3).
    pub geoip: Option<std::sync::Arc<crate::geoip::GeoIp>>,
    tab: Tab,
    focused: Option<InfoHash>,
    selected: usize,

    general: Option<GeneralDetail>,

    peers_for: Option<InfoHash>,
    peers: Vec<PeerRow>,
    peer_order: Vec<usize>,
    peer_sort: (PeerCol, bool),
    peer_sel: HashSet<String>,
    peer_scroll: UniformListScrollHandle,

    files_for: Option<InfoHash>,
    files: Vec<FileRow>,
    tree: FileTree,
    /// Selected node paths (stable across refreshes).
    file_sel: HashSet<String>,
    file_anchor: Option<usize>,
    file_scroll: UniformListScrollHandle,
    media: Option<mediainfo::Inspection>,

    trackers_for: Option<InfoHash>,
    trackers: Vec<TrackerRow>,
    tracker_sel: Option<usize>,

    log_min: Level,
    log_global: bool,
    log_scroll: ScrollHandle,
    log_seen: usize,

    menu: Option<(Entity<ContextMenu>, Subscription)>,
    focus: FocusHandle,
    /// Tab stops for the tab bar (E11.3).
    tab_focus: Vec<FocusHandle>,
    dismiss_focus: FocusHandle,
}

impl EventEmitter<DetailEvent> for DetailPane {}

impl Focusable for DetailPane {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl DetailPane {
    pub fn new(store: Arc<RwLock<Store>>, tab: Tab, cx: &mut Context<Self>) -> Self {
        DetailPane {
            store,
            engine: None,
            paths: Default::default(),
            global: GlobalStats::default(),
            geoip: None,
            tab,
            focused: None,
            selected: 0,
            general: None,
            peers_for: None,
            peers: Vec::new(),
            peer_order: Vec::new(),
            peer_sort: (PeerCol::Down, true),
            peer_sel: HashSet::new(),
            peer_scroll: UniformListScrollHandle::new(),
            files_for: None,
            files: Vec::new(),
            tree: FileTree::default(),
            file_sel: HashSet::new(),
            file_anchor: None,
            file_scroll: UniformListScrollHandle::new(),
            media: None,
            trackers_for: None,
            trackers: Vec::new(),
            tracker_sel: None,
            log_min: Level::Info,
            log_global: false,
            log_scroll: ScrollHandle::new(),
            log_seen: 0,
            menu: None,
            focus: cx.focus_handle(),
            tab_focus: Tab::ALL
                .iter()
                .map(|_| cx.focus_handle().tab_stop(true))
                .collect(),
            dismiss_focus: cx.focus_handle().tab_stop(true),
        }
    }

    pub fn tab(&self) -> Tab {
        self.tab
    }

    /// The Tab stop of tab bar entry `i` (tests).
    #[doc(hidden)]
    pub fn tab_focus(&self, i: usize) -> FocusHandle {
        self.tab_focus[i].clone()
    }

    /// Peer addresses in display order and the visible file rows' names (tests).
    #[doc(hidden)]
    pub fn debug_rows(&self) -> (Vec<String>, Vec<String>) {
        let peers = self
            .peer_order
            .iter()
            .map(|&i| peers::address(&self.peers[i]))
            .collect();
        let files = (0..self.tree.len())
            .filter_map(|r| self.tree.row(r).map(|(_, n)| n.name.clone()))
            .collect();
        (peers, files)
    }

    /// The files' priorities as last sent or polled (tests).
    #[doc(hidden)]
    pub fn debug_priorities(&self) -> Vec<i64> {
        self.files.iter().map(|f| f.priority).collect()
    }

    /// The tier after the focused torrent's last one, for added trackers.
    pub fn next_tier(&self) -> i64 {
        self.trackers
            .iter()
            .map(|t| t.group)
            .max()
            .map_or(0, |t| t + 1)
    }

    pub fn set_store(&mut self, store: Arc<RwLock<Store>>) {
        self.store = store;
        self.focused = None;
        self.clear_cache();
    }

    fn clear_cache(&mut self) {
        self.general = None;
        self.peers_for = None;
        self.files_for = None;
        self.media = None;
        self.trackers_for = None;
    }

    /// The table's focus changed. Cached data for another torrent is dropped.
    pub fn set_focus(
        &mut self,
        focused: Option<InfoHash>,
        selected: usize,
        cx: &mut Context<Self>,
    ) {
        if self.focused != focused {
            self.focused = focused;
            self.peer_sel.clear();
            self.file_sel.clear();
            self.file_anchor = None;
            self.media = None;
            self.tracker_sel = None;
            self.log_seen = 0;
            self.poll();
        }
        self.selected = selected;
        cx.notify();
    }

    /// Tell the engine what to poll.
    fn poll(&self) {
        if let Some(e) = &self.engine {
            e.set_selected(self.focused, detail_tab(self.tab));
        }
    }

    pub fn apply(&mut self, d: Detail, cx: &mut Context<Self>) {
        match d {
            Detail::General(g) if Some(g.hash) == self.focused => self.general = Some(g),
            Detail::Peers(h, rows) if Some(h) == self.focused => {
                self.peers_for = Some(h);
                self.peers = rows;
                self.sort_peers();
            }
            Detail::Files(h, rows) if Some(h) == self.focused => {
                let prev = (self.files_for == Some(h)).then_some(&self.tree);
                self.tree = FileTree::build(&rows, prev);
                self.files = rows;
                self.files_for = Some(h);
            }
            Detail::Trackers(h, rows) if Some(h) == self.focused => {
                self.trackers_for = Some(h);
                self.trackers = rows;
            }
            _ => return,
        }
        cx.notify();
    }

    /// Open `tab` (the screenshot hook's `app:tab:<name>`).
    pub fn show_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.set_tab(tab, cx);
    }

    fn set_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if self.tab != tab {
            self.tab = tab;
            self.media = None;
            self.poll();
            cx.emit(DetailEvent::TabChanged(tab));
            cx.notify();
        }
    }

    /// Send a detail action for the focused torrent.
    fn send(&self, action: Action) {
        if let (Some(e), Some(h)) = (&self.engine, self.focused) {
            e.send(action, vec![h]);
        }
    }

    fn copy(&mut self, text: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        cx.emit(DetailEvent::Toast("Copied".into(), false));
    }

    fn open_menu(
        &mut self,
        items: Vec<MenuItem>,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
        on_select: impl Fn(&mut Self, String, &mut Context<Self>) + 'static,
    ) {
        let menu = cx.new(|_| ContextMenu::controlled(items, true).anchor_at(at));
        let sub = cx.subscribe_in(&menu, window, move |this, _, ev: &ItemSelected, _, cx| {
            on_select(this, ev.0.clone(), cx);
            this.menu = None;
            cx.notify();
        });
        self.menu = Some((menu, sub));
        cx.notify();
    }

    /// The inspector's head (E24.5, frame 2a): a 40×40 file-kind badge, the name, `size ·
    /// status`, and the tabs as a segmented control.
    fn head(&self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let (badge, name, sub): (SharedString, SharedString, SharedString) = {
            let store = self.store.read().unwrap();
            match self.focused.and_then(|h| store.id(&h)) {
                _ if self.selected > 1 => (
                    format!("{}", self.selected).into(),
                    format!("{} torrents selected", self.selected).into(),
                    "Actions apply to all of them".into(),
                ),
                Some(r) => {
                    let (h, c) = (store.hot(r), store.cold(r));
                    let multi = h.has(blackbird_core::store::flag::MULTI_FILE);
                    (
                        kind_badge(&c.name, multi).into(),
                        c.name.to_string().into(),
                        format!(
                            "{} · {}",
                            blackbird_core::format::bytes(h.size),
                            h.status.label()
                        )
                        .into(),
                    )
                }
                None => ("".into(), "No torrent selected".into(), "".into()),
            }
        };
        let mut tabs = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(2.))
            .p(px(2.))
            .rounded(px(7.))
            .border_1()
            .border_color(p.border)
            .bg(p.background);
        for (k, tab) in Tab::ALL.into_iter().enumerate() {
            let on = self.tab == tab;
            let hover = p.control_hover;
            let ring = p.focus;
            tabs = tabs.child(
                div()
                    .track_focus(&self.tab_focus[k])
                    .focus_visible(move |s| s.border_2().border_color(ring))
                    .id(SharedString::from(format!("tab-{tab:?}")))
                    .debug_selector(move || format!("tab-{tab:?}"))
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
                    .on_click(cx.listener(move |this, _, _, cx| this.set_tab(tab, cx)))
                    .child(tab.label()),
            );
        }
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(14.))
            .px(px(16.))
            .pt(px(16.))
            .pb(px(12.))
            .border_b_1()
            .border_color(p.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .id("inspector-badge")
                            .debug_selector(|| "inspector-badge".into())
                            .size(px(40.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(8.))
                            .border_1()
                            .border_color(p.border)
                            .bg(p.background)
                            .text_size(px(10.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.accent_bright)
                            .child(badge),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(name),
                            )
                            .child(
                                crate::ui::numerals(div())
                                    .text_size(px(11.))
                                    .text_color(p.text_muted)
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(sub),
                            ),
                    )
                    .child(crate::ui::tab_stop(
                        crate::ui::icon_button(
                            "dismiss-inspector",
                            "x",
                            "Close inspector",
                            "Deselect torrents and close inspector",
                            p.text_muted,
                            p,
                            true,
                            cx.listener(|_, _, _, cx| cx.emit(DetailEvent::Dismiss)),
                        )
                        .debug_selector(|| "dismiss-inspector".into()),
                        Some(&self.dismiss_focus),
                        p,
                    )),
            )
            .child(tabs)
    }
}

/// The badge's text: the file's extension ("ISO"), or "DIR" for a multi-file torrent.
pub fn kind_badge(name: &str, multi_file: bool) -> String {
    if multi_file {
        return "DIR".into();
    }
    match name.rsplit_once('.') {
        Some((_, ext))
            if (1..=4).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphanumeric()) =>
        {
            ext.to_ascii_uppercase()
        }
        _ => "FILE".into(),
    }
}

impl Render for DetailPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let has_row = {
            let store = self.store.read().unwrap();
            self.focused.and_then(|h| store.id(&h)).is_some()
        };
        let body: AnyElement = if !has_row && !(self.tab == Tab::Log && self.log_global) {
            div()
                .p(px(12.))
                .text_color(p.text_muted)
                .child("Select a torrent")
                .into_any_element()
        } else {
            match self.tab {
                Tab::General => self.general_tab(&p, window, cx).into_any_element(),
                Tab::Peers => self.peers_tab(&p, cx).into_any_element(),
                Tab::Files => self.files_tab(&p, cx).into_any_element(),
                Tab::Trackers => self.trackers_tab(&p, cx).into_any_element(),
                Tab::Log => self.log_tab(&p, cx).into_any_element(),
            }
        };
        div()
            .id("detail-pane")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(p.surface)
            .text_color(p.text)
            .child(self.head(&p, cx))
            .child(div().flex_1().min_h_0().flex().flex_col().child(body))
            .children(self.menu.as_ref().map(|(m, _)| m.clone()))
    }
}

pub fn detail_tab(t: Tab) -> DetailTab {
    match t {
        Tab::General => DetailTab::General,
        Tab::Peers => DetailTab::Peers,
        Tab::Files => DetailTab::Files,
        Tab::Trackers => DetailTab::Trackers,
        Tab::Log => DetailTab::Log,
    }
}

/// A small text button used in tab toolbars.
fn small_button(
    id: impl Into<gpui::ElementId>,
    text: impl Into<SharedString>,
    on: bool,
    p: &Palette,
) -> gpui::Stateful<gpui::Div> {
    let hover = p.control_hover;
    div()
        .id(id)
        .h(px(22.))
        .px(px(8.))
        .flex()
        .items_center()
        .rounded(px(4.))
        .text_size(px(11.))
        .cursor_pointer()
        .border_1()
        .border_color(if on { p.accent_bright } else { p.input_border })
        .when(on, |d| d.bg(p.accent).text_color(p.accent_text))
        .when(!on, move |d| d.hover(move |s| s.bg(hover)))
        .child(text.into())
}

#[cfg(test)]
mod tests {
    use super::kind_badge;

    #[test]
    fn badges_name_the_file_kind() {
        assert_eq!(kind_badge("debian-13.1.0-amd64-DVD-1.iso", false), "ISO");
        assert_eq!(kind_badge("linux-6.14.9.tar.xz", false), "XZ");
        assert_eq!(kind_badge("Big Buck Bunny (2008) 1080p", false), "FILE");
        assert_eq!(kind_badge("some.release.name", true), "DIR");
    }
}
