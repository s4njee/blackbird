//! The detail pane (plan E7): General, Peers, Files, Trackers and Log tabs for the focused
//! torrent. Only the open tab is polled; switching tabs shows what was cached, then refreshes.

mod files;
mod general;
mod log_tab;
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

/// Row height inside the tabs' lists.
pub const ROW: f32 = 22.0;

pub enum DetailEvent {
    TabChanged(Tab),
    Toast(String, bool),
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
    pub local_files: bool,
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
            local_files: false,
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

    fn set_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if self.tab != tab {
            self.tab = tab;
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

    fn tab_bar(&self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let name: SharedString = if self.selected > 1 {
            format!("{} selected", self.selected).into()
        } else {
            let store = self.store.read().unwrap();
            self.focused
                .and_then(|h| store.id(&h))
                .map(|r| store.cold(r).name.to_string().into())
                .unwrap_or_default()
        };
        let mut tabs = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(2.))
            .px(px(8.))
            .py(px(4.))
            .border_b_1()
            .border_color(p.border);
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
                    .h(px(24.))
                    .px(px(10.))
                    .flex()
                    .flex_none()
                    .items_center()
                    .rounded(px(4.))
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .cursor_pointer()
                    .bg(if on {
                        p.accent
                    } else {
                        gpui::transparent_black()
                    })
                    .text_color(if on { p.accent_text } else { p.text_muted })
                    .when(!on, move |d| d.hover(move |s| s.bg(hover)))
                    .on_click(cx.listener(move |this, _, _, cx| this.set_tab(tab, cx)))
                    .child(tab.label()),
            );
        }
        tabs.child(div().flex_1().min_w(px(8.))).child(
            div()
                .min_w_0()
                .max_w(px(560.))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_color(p.text_muted)
                .child(name),
        )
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
            .child(self.tab_bar(&p, cx))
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

/// A list header cell.
fn head(text: &'static str, width: Option<f32>, right: bool, p: &Palette) -> gpui::Div {
    let d = div()
        .px(px(6.))
        .flex()
        .items_center()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_color(p.text_muted)
        .text_size(px(11.))
        .font_weight(FontWeight::MEDIUM)
        .when(right, |d| d.justify_end());
    match width {
        Some(w) => d.w(px(w)).flex_none(),
        None => d.flex_1().min_w(px(120.)),
    }
    .child(text)
}

/// A list body cell.
fn cell(text: impl Into<SharedString>, width: Option<f32>, right: bool) -> gpui::Div {
    let d = div()
        .px(px(6.))
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .when(right, |d| d.flex().justify_end());
    match width {
        Some(w) => d.w(px(w)).flex_none(),
        None => d.flex_1().min_w(px(120.)),
    }
    .child(text.into())
}

/// A slim progress bar with a percentage.
fn progress(frac: f32, color: gpui::Hsla, width: f32, p: &Palette) -> gpui::Div {
    let frac = frac.clamp(0., 1.);
    div()
        .w(px(width))
        .flex_none()
        .px(px(6.))
        .flex()
        .items_center()
        .gap(px(6.))
        .child(
            div().flex_1().h(px(4.)).rounded(px(2.)).bg(p.track).child(
                div()
                    .h_full()
                    .rounded(px(2.))
                    .w(gpui::relative(frac))
                    .bg(color),
            ),
        )
        .child(
            crate::ui::numerals(div())
                .w(px(40.))
                .flex()
                .justify_end()
                .text_size(px(11.))
                .child(format!("{:.1}%", frac * 100.)),
        )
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
