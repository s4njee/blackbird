//! The torrent table view (plan E4.1–E4.6): a virtualized `uniform_list` of 26 px rows
//! with a sticky header that sorts, resizes and reorders columns.

use std::ops::Range;
use std::sync::{Arc, RwLock};

use blackbird_core::{InfoHash, Status, Store, StoreDelta};
use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels,
    Point, Render, ScrollHandle, ScrollStrategy, SharedString, Styled, Subscription,
    UniformListScrollHandle, Window, div, prelude::*, px, relative, uniform_list,
};
use mkit::context_menu::{ContextMenu, ItemSelected, MenuItem};

use super::columns::{Align, ColumnId, ColumnLayout, SPECS};
use super::model::{RowView, TableModel};
use crate::actions::*;
use crate::assets::SANS;
use crate::state::SortState;
use crate::theme::{Palette, palette};
use crate::ui::{bar_color, dot, icon, label_color, numerals, status_color};

/// Row height in the default ("comfortable") density; compact rows are 22 px.
pub const ROW_HEIGHT: f32 = 26.0;
pub const COMPACT_ROW_HEIGHT: f32 = 22.0;
/// Frame 2a's header row.
const HEADER_HEIGHT: f32 = 24.0;
const CELL_PAD: f32 = 8.0;
/// The leading state-dot column (a 7 px dot).
const DOT_COLUMN: f32 = 22.0;

/// What the table tells its owner.
#[derive(Debug, Clone)]
pub enum TableEvent {
    SelectionChanged,
    /// Columns or sort changed (persist them).
    LayoutChanged,
    /// Rows on screen changed (poll them every second).
    VisibleRows(Vec<InfoHash>),
    /// A row context-menu item was chosen.
    Command(String),
    /// "Clear filter" in the empty state.
    ClearFilter,
    /// The empty state's "Add torrent" / "Add magnet" buttons.
    AddFiles,
    AddLinks,
    /// Torrents dragged within the `#`-sorted table: put them before this row (E10.2).
    QueueDrop {
        dragged: InfoHash,
        before: InfoHash,
    },
}

/// Payload while dragging torrents (onto a sidebar category, E5.2). The receiver resolves
/// `hash` to the whole selection when that row is selected.
#[derive(Clone, Debug)]
pub struct TorrentDrag {
    pub hash: InfoHash,
    pub count: usize,
}

/// Payload while dragging a header to reorder columns.
#[derive(Clone)]
struct ColumnDrag(ColumnId, SharedString);

struct DragPreview(SharedString);

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        div()
            .px(px(8.))
            .py(px(3.))
            .rounded(px(4.))
            .bg(p.accent)
            .border_1()
            .border_color(p.accent_bright)
            .text_color(p.accent_text)
            .text_size(px(11.))
            .child(self.0.clone())
    }
}

/// Where the table is in its life, for the empty state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Disconnected,
    Loading,
    Ready,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TablePress {
    Background,
    Row,
    SelectedRow(InfoHash),
}

pub struct TorrentTable {
    pub model: TableModel,
    store: Arc<RwLock<Store>>,
    pub layout: ColumnLayout,
    scroll: UniformListScrollHandle,
    hscroll: ScrollHandle,
    focus: FocusHandle,
    visible: Range<usize>,
    published: Range<usize>,
    resizing: Option<(ColumnId, Pixels, f32)>,
    press: TablePress,
    pub freeze_on_hover: bool,
    hovered: bool,
    pub phase: Phase,
    /// The daemon's files are on this machine (enables "Open folder").
    pub local_files: bool,
    /// [`ROW_HEIGHT`] or [`COMPACT_ROW_HEIGHT`] (E9.1 Appearance → density).
    pub row_height: f32,
    menu: Option<(Entity<ContextMenu>, Subscription)>,
    /// Benchmark mode (`BLACKBIRD_AUTOSCROLL=rows-per-frame`): scroll continuously.
    autoscroll: Option<f32>,
    scroll_offset: f32,
}

impl EventEmitter<TableEvent> for TorrentTable {}

impl Focusable for TorrentTable {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TorrentTable {
    pub fn new(
        store: Arc<RwLock<Store>>,
        layout: ColumnLayout,
        sort: SortState,
        cx: &mut Context<Self>,
    ) -> Self {
        TorrentTable {
            model: TableModel::new(sort),
            store,
            layout,
            scroll: UniformListScrollHandle::new(),
            hscroll: ScrollHandle::new(),
            focus: cx.focus_handle().tab_stop(true),
            visible: 0..0,
            published: 0..0,
            resizing: None,
            press: TablePress::Background,
            freeze_on_hover: true,
            hovered: false,
            phase: Phase::Disconnected,
            local_files: false,
            row_height: ROW_HEIGHT,
            menu: None,
            autoscroll: std::env::var("BLACKBIRD_AUTOSCROLL")
                .ok()
                .and_then(|v| v.parse().ok())
                .or_else(|| std::env::var_os("BLACKBIRD_PERF_RUN").map(|_| 3.0)),
            scroll_offset: 0.0,
        }
    }

    /// Point at a new store (after switching profiles) and rebuild.
    pub fn set_store(&mut self, store: Arc<RwLock<Store>>, cx: &mut Context<Self>) {
        self.store = store;
        self.rebuild(cx);
    }

    pub fn rebuild(&mut self, cx: &mut Context<Self>) {
        let store = self.store.clone();
        self.model.rebuild(&store.read().unwrap());
        cx.notify();
    }

    pub fn apply(&mut self, delta: &StoreDelta, cx: &mut Context<Self>) {
        let store = self.store.clone();
        let changed = self.model.apply(&store.read().unwrap(), delta);
        if !delta.removed.is_empty() {
            cx.emit(TableEvent::SelectionChanged);
        }
        if changed {
            cx.notify();
        }
    }

    pub fn selected(&self) -> Vec<InfoHash> {
        self.model.selection.hashes()
    }

    pub fn focused(&self) -> Option<InfoHash> {
        self.model.selection.focus()
    }

    /// Sort by `col` as a header click would (the perf run uses it).
    pub fn sort_column(&mut self, col: ColumnId, cx: &mut Context<Self>) {
        self.sort_by(col, cx);
    }

    fn sort_by(&mut self, col: ColumnId, cx: &mut Context<Self>) {
        let store = self.store.clone();
        self.model.toggle_sort(&store.read().unwrap(), col);
        cx.emit(TableEvent::LayoutChanged);
        cx.notify();
    }

    fn select_changed(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        if let Some(i) = index {
            self.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
        }
        cx.emit(TableEvent::SelectionChanged);
        cx.notify();
    }

    pub fn clear_selection(&mut self, cx: &mut Context<Self>) {
        if !self.model.selection.is_empty() || self.focused().is_some() {
            self.model.clear_selection();
            self.select_changed(None, cx);
        }
    }

    pub fn reset_columns(&mut self, cx: &mut Context<Self>) {
        self.layout = ColumnLayout::default();
        cx.emit(TableEvent::LayoutChanged);
        cx.notify();
    }

    /// Select only row `i` (and tell the owner).
    pub fn select_index(&mut self, i: usize, cx: &mut Context<Self>) {
        self.model.click(i);
        self.select_changed(Some(i), cx);
    }

    /// Move the selection off rows that are being removed.
    pub fn select_after_removal(&mut self, removed: &[InfoHash], cx: &mut Context<Self>) {
        let store = self.store.clone();
        let i = self
            .model
            .select_after_removal(&store.read().unwrap(), removed);
        self.select_changed(i, cx);
    }

    fn move_by(&mut self, delta: isize, extend: bool, cx: &mut Context<Self>) {
        let store = self.store.clone();
        let i = self.model.move_focus(&store.read().unwrap(), delta, extend);
        self.select_changed(i, cx);
    }

    fn page(&self) -> isize {
        (self.visible.len().max(2) - 1) as isize
    }

    fn row_mouse_down(
        &mut self,
        i: usize,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.press = TablePress::Row;
        window.focus(&self.focus, cx);
        let store = self.store.clone();
        if ev.modifiers.shift {
            self.model.extend_to(&store.read().unwrap(), i);
        } else if ev.modifiers.secondary() {
            self.model.toggle(i);
        } else if let Some(row) = self.model.row(i)
            && self.model.selection.len() == 1
            && self.model.selection.contains(&row.hash)
        {
            // Wait for the completed click so pressing a selected row to
            // start a drag does not deselect it or resize the table.
            self.press = TablePress::SelectedRow(row.hash);
            return;
        } else {
            self.model.click(i);
        }
        self.select_changed(None, cx);
    }

    fn row_clicked(&mut self, hash: InfoHash, event: &ClickEvent, cx: &mut Context<Self>) {
        let press = std::mem::replace(&mut self.press, TablePress::Row);
        if press == TablePress::SelectedRow(hash)
            && event.standard_click()
            && self.model.selection.len() == 1
            && self.model.selection.contains(&hash)
        {
            self.clear_selection(cx);
        }
    }

    fn row_right_click(
        &mut self,
        i: usize,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(row) = self.model.row(i)
            && !self.model.selection.contains(&row.hash)
        {
            self.model.click(i);
            self.select_changed(None, cx);
        }
        let n = self.model.selection.len();
        let many = if n > 1 {
            format!(" ({n})")
        } else {
            String::new()
        };
        let mut items = vec![
            MenuItem::new("resume", format!("Resume{many}")).shortcut(keys("secondary-r")),
            MenuItem::new("pause", format!("Pause{many}")).shortcut(keys("secondary-p")),
            MenuItem::new("stop", format!("Stop{many}")),
            MenuItem::new("recheck", "Force recheck").shortcut(keys("secondary-shift-r")),
            MenuItem::new("reannounce", "Force reannounce"),
            MenuItem::new("copy", "Copy").submenu(vec![
                MenuItem::new("copy-name", "Name"),
                MenuItem::new("copy-hash", "Info hash"),
                MenuItem::new("copy-magnet", "Magnet link"),
                MenuItem::new("copy-path", "Save path"),
            ]),
            MenuItem::new("queue", "Queue").submenu(vec![
                MenuItem::new("queue-top", "Move to top"),
                MenuItem::new("queue-up", "Move up").shortcut(keys("secondary-up")),
                MenuItem::new("queue-down", "Move down").shortcut(keys("secondary-down")),
                MenuItem::new("queue-bottom", "Move to bottom"),
            ]),
            MenuItem::new("force", "Force start").checked(self.all_forced()),
            MenuItem::new("category", "Set category").submenu(self.category_items()),
            MenuItem::new("move", format!("Move storage{many}…")),
            MenuItem::new("limits", "Speed limits…"),
            MenuItem::new("remove", format!("Remove{many}…")).shortcut(keys("delete")),
            MenuItem::new("remove-data", format!("Remove{many} and delete data…"))
                .shortcut(keys("shift-delete")),
        ];
        if self.local_files {
            items.insert(5, MenuItem::new("open-folder", "Open folder"));
            items.insert(6, MenuItem::new("extract", "Extract now"));
        }
        self.open_menu(items, ev.position, window, cx, |_, id, cx| {
            cx.emit(TableEvent::Command(id))
        });
    }

    /// Whether every selected torrent is force-started.
    fn all_forced(&self) -> bool {
        let store = self.store.read().unwrap();
        !self.model.selection.is_empty()
            && self.model.selection.iter().all(|h| {
                store
                    .id(h)
                    .is_some_and(|r| store.hot(r).has(blackbird_core::store::flag::FORCED))
            })
    }

    /// The "Set category" submenu: every category (checked when the whole selection has
    /// it), None, and New category… (E6.7).
    fn category_items(&self) -> Vec<MenuItem> {
        let store = self.store.read().unwrap();
        let mut cats: Vec<String> = store
            .counts()
            .by_category
            .keys()
            .filter(|c| !c.is_empty())
            .map(|c| c.to_string())
            .collect();
        cats.sort();
        let current: std::collections::HashSet<String> = self
            .model
            .selection
            .iter()
            .filter_map(|h| store.id(h).map(|r| store.cold(r).category.to_string()))
            .collect();
        let only = |c: &str| current.len() == 1 && current.contains(c);
        let mut items: Vec<MenuItem> = cats
            .iter()
            .map(|c| MenuItem::new(format!("cat:{c}"), c.clone()).checked(only(c)))
            .collect();
        items.push(MenuItem::new("cat:", "None").checked(only("")));
        items.push(MenuItem::new("new-category", "New category…"));
        items
    }

    fn header_right_click(
        &mut self,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut items: Vec<MenuItem> = self
            .layout
            .0
            .iter()
            .filter(|c| c.id != ColumnId::Name)
            .map(|c| MenuItem::new(format!("col:{:?}", c.id), c.id.spec().title).checked(c.visible))
            .collect();
        items.push(MenuItem::new("reset-columns", "Reset columns"));
        let freeze = self.freeze_on_hover;
        items.push(MenuItem::new("freeze", "Hold order while hovering").checked(freeze));
        self.open_menu(items, ev.position, window, cx, |this, id, cx| {
            if id == "reset-columns" {
                this.layout = ColumnLayout::default();
            } else if id == "freeze" {
                this.freeze_on_hover = !this.freeze_on_hover;
            } else if let Some(col) = SPECS.iter().find(|s| format!("col:{:?}", s.id) == id) {
                this.layout.toggle(col.id);
            }
            cx.emit(TableEvent::LayoutChanged);
            cx.notify();
        });
    }

    fn open_menu(
        &mut self,
        items: Vec<MenuItem>,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
        on_select: impl Fn(&mut Self, String, &mut Context<Self>) + 'static,
    ) {
        let focus = self.focus.clone();
        let menu = cx.new(|_| {
            ContextMenu::controlled(items, true)
                .anchor_at(at)
                .return_focus_to(&focus)
        });
        let sub = cx.subscribe_in(&menu, window, move |this, _, ev: &ItemSelected, _, cx| {
            on_select(this, ev.0.clone(), cx);
            this.menu = None;
            cx.notify();
        });
        self.menu = Some((menu, sub));
        cx.notify();
    }

    fn header(&self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let sort = self.model.sort();
        let mut row = div()
            .flex()
            .flex_none()
            .h(px(HEADER_HEIGHT))
            .items_center()
            .bg(p.background)
            .border_b_1()
            .border_color(p.border)
            .text_size(px(11.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.text_muted)
            .on_mouse_down(MouseButton::Right, cx.listener(Self::header_right_click))
            .child(div().w(px(DOT_COLUMN)).flex_none());
        for c in self.layout.visible() {
            let spec = c.id.spec();
            let sorted = sort.column == c.id;
            let col = c.id;
            let title: SharedString = spec.title.into();
            let mut cell = div()
                .id(SharedString::from(format!("hdr-{col:?}")))
                .debug_selector(move || format!("hdr-{col:?}"))
                .relative()
                .h_full()
                .flex()
                .items_center()
                .gap(px(4.))
                .px(px(CELL_PAD))
                .cursor_pointer()
                .when(sorted, |d| d.text_color(p.text))
                .when(spec.align == Align::Right, |d| d.justify_end())
                .on_click(cx.listener(move |this, _, _, cx| this.sort_by(col, cx)))
                .on_drag(ColumnDrag(col, title.clone()), |d, _, _, cx| {
                    cx.new(|_| DragPreview(d.1.clone()))
                })
                .drag_over::<ColumnDrag>({
                    let accent = p.accent_bright;
                    move |s, _, _, _| s.border_l_2().border_color(accent)
                })
                .on_drop(cx.listener(move |this, d: &ColumnDrag, _, cx| {
                    this.layout.move_before(d.0, col);
                    cx.emit(TableEvent::LayoutChanged);
                    cx.notify();
                }))
                .child(title)
                .when(sorted, |d| {
                    d.child(icon(
                        if sort.descending {
                            "chevron-down"
                        } else {
                            "chevron-up"
                        },
                        10.,
                        p.text,
                    ))
                })
                // Resize handle on the right edge.
                .child(
                    div()
                        .id(SharedString::from(format!("resize-{col:?}")))
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .right(px(-3.))
                        .w(px(6.))
                        .cursor_col_resize()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                let w = this
                                    .layout
                                    .0
                                    .iter()
                                    .find(|c| c.id == col)
                                    .map(|c| c.width)
                                    .unwrap_or(80.0);
                                this.resizing = Some((col, ev.position.x, w));
                            }),
                        ),
                );
            cell = if col == ColumnId::Name {
                cell.flex_1().min_w(px(c.width))
            } else {
                cell.w(px(c.width)).flex_none()
            };
            row = row.child(cell);
        }
        row
    }

    fn render_row(&self, i: usize, r: &RowView, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let hash = r.hash;
        let selected = self.model.selection.contains(&r.hash);
        let focused = self.model.selection.focus() == Some(r.hash);
        // Frame 2a: flat rows; the selection is an accent fill with a 3 px inset bar.
        let bg = if selected { p.accent } else { p.background };
        let text = if selected { p.accent_text } else { p.text };
        let hover = p.hover;
        let mut row = div()
            .id(("row", i))
            .debug_selector(move || format!("row-{i}"))
            .relative()
            .flex()
            // uniform_list lays items out as roots; without a width they shrink to content.
            .w_full()
            .h(px(self.row_height))
            .items_center()
            .bg(bg)
            .text_size(px(12.))
            .text_color(text)
            .when(!selected, move |d| d.hover(move |s| s.bg(hover)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev, w, cx| this.row_mouse_down(i, ev, w, cx)),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev, w, cx| this.row_right_click(i, ev, w, cx)),
            )
            .on_click(cx.listener(move |this, event, _, cx| this.row_clicked(hash, event, cx)));
        let count = if selected {
            self.model.selection.len()
        } else {
            1
        };
        // Sorted by queue position, rows reorder the queue by drag and drop (E10.2).
        if self.model.sort().column == ColumnId::Queue {
            let before = r.hash;
            let accent = p.accent_bright;
            row = row
                .drag_over::<TorrentDrag>(move |st, _, _, _| st.border_t_2().border_color(accent))
                .on_drop(cx.listener(move |_, d: &TorrentDrag, _, cx| {
                    if d.hash != before {
                        cx.emit(TableEvent::QueueDrop {
                            dragged: d.hash,
                            before,
                        });
                    }
                }));
        }
        row = row.on_drag(
            TorrentDrag {
                hash: r.hash,
                count,
            },
            |d, _, _, cx| {
                let text = if d.count == 1 {
                    "1 torrent".to_owned()
                } else {
                    format!("{} torrents", d.count)
                };
                cx.new(|_| DragPreview(text.into()))
            },
        );
        if selected || focused {
            row = row.child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .bottom_0()
                    .w(px(3.))
                    .bg(if selected { p.accent_bright } else { p.border }),
            );
        }
        row = row.child(
            div()
                .w(px(DOT_COLUMN))
                .flex_none()
                .flex()
                .justify_end()
                .pr(px(1.))
                .child(
                    div()
                        .size(px(7.))
                        .rounded_full()
                        .bg(status_color(r.status, p)),
                ),
        );
        for c in self.layout.visible() {
            row = row.child(self.cell(c.id, c.width, r, selected, p));
        }
        row.into_any_element()
    }

    fn cell(
        &self,
        col: ColumnId,
        width: f32,
        r: &RowView,
        selected: bool,
        p: &Palette,
    ) -> AnyElement {
        let spec = col.spec();
        let mut cell = div()
            .h_full()
            .flex()
            .items_center()
            .px(px(CELL_PAD))
            .overflow_hidden();
        cell = if col == ColumnId::Name {
            cell.flex_1().min_w(px(width))
        } else {
            cell.w(px(width)).flex_none()
        };
        if spec.align == Align::Right {
            cell = cell.justify_end();
        }
        if spec.numeric {
            cell = numerals(cell);
        }
        let muted = if selected {
            p.accent_text
        } else {
            p.text_muted
        };
        let dim = if selected { p.accent_text } else { p.text_dim };
        if col == ColumnId::Name {
            // The text sits in an absolutely positioned child so a long name can never widen
            // the flexible column and push the others out of line with the header.
            return cell
                .relative()
                .child(
                    div()
                        .absolute()
                        .left(px(CELL_PAD))
                        .right(px(CELL_PAD))
                        .top_0()
                        .bottom_0()
                        .flex()
                        .items_center()
                        .child(
                            div()
                                .w_full()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .when(!selected, |d| d.text_color(name_color(r.status, p)))
                                .child(r.name.clone()),
                        ),
                )
                .into_any_element();
        }
        let content: AnyElement = match col {
            ColumnId::Progress => div()
                .flex()
                .items_center()
                .gap(px(6.))
                .w_full()
                .child(
                    div()
                        .flex_1()
                        .h(px(4.))
                        .rounded_full()
                        .bg(p.track)
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .w(relative(r.progress))
                                .rounded_full()
                                .bg(bar_color(r.status, p)),
                        ),
                )
                .child(
                    div()
                        // Wide enough for "100.0%" in the sidebar's font; never wrapped.
                        .w(px(44.))
                        .flex_none()
                        .text_right()
                        .whitespace_nowrap()
                        .text_size(px(11.))
                        .text_color(muted)
                        .child(r.progress_text.clone()),
                )
                .into_any_element(),
            ColumnId::Status => {
                let color = if selected {
                    p.accent_text
                } else {
                    status_color(r.status, p)
                };
                let label = r.status_text.clone();
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_color(color)
                    .child(dot(status_color(r.status, p)))
                    .child(label)
                    .into_any_element()
            }
            ColumnId::Down => div()
                .text_color(if r.down_active && !selected {
                    p.rate_down
                } else if r.down_active {
                    p.accent_text
                } else {
                    dim
                })
                .child(r.down.clone())
                .into_any_element(),
            ColumnId::Up => div()
                .text_color(if r.up_active && !selected {
                    p.rate_up
                } else if r.up_active {
                    p.accent_text
                } else {
                    dim
                })
                .child(r.up.clone())
                .into_any_element(),
            // Frame 2a: an errored torrent says so here, and a check shows its progress.
            ColumnId::Eta => match r.status {
                Status::Errored => div()
                    .text_color(if selected { p.accent_text } else { p.danger })
                    .child("error")
                    .into_any_element(),
                Status::Checking => div()
                    .text_color(muted)
                    .child(format!("{}%", (r.progress * 100.).floor() as u32))
                    .into_any_element(),
                _ => div()
                    .text_color(if r.eta.as_ref() == "—" {
                        dim
                    } else {
                        text_for(selected, p)
                    })
                    .child(r.eta.clone())
                    .into_any_element(),
            },
            ColumnId::Category if r.category.is_empty() => div().into_any_element(),
            ColumnId::Category => {
                let color = label_color(&r.category, p);
                div()
                    .min_w_0()
                    .px(px(6.))
                    .h(px(16.))
                    .flex()
                    .items_center()
                    .rounded(px(8.))
                    .bg(color.opacity(0.14))
                    .text_size(px(11.))
                    .text_color(color)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(r.category.clone())
                    .into_any_element()
            }
            ColumnId::Queue => div()
                .text_size(px(11.))
                .text_color(dim)
                .child(r.queue.clone())
                .into_any_element(),
            ColumnId::Tracker | ColumnId::SavePath => div()
                .text_color(muted)
                .text_ellipsis()
                .whitespace_nowrap()
                .overflow_hidden()
                .child(r.text(col))
                .into_any_element(),
            ColumnId::Added | ColumnId::CompletedOn | ColumnId::InfoHash => div()
                .text_size(px(11.))
                .text_color(muted)
                .whitespace_nowrap()
                .child(r.text(col))
                .into_any_element(),
            _ => div()
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .child(r.text(col))
                .into_any_element(),
        };
        cell.child(content).into_any_element()
    }

    fn render_rows(
        &mut self,
        range: Range<usize>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let p = palette(cx);
        let out = range
            .clone()
            .filter_map(|i| {
                self.model
                    .row(i)
                    .map(|r| self.render_row(i, &r.clone(), &p, cx))
            })
            .collect();
        // `uniform_list` also calls this with `0..1` to measure row size. That isn't the
        // visible range; treating it as one makes every frame look like a scroll and
        // re-renders forever.
        let measuring = range == (0..1) && self.model.len() > 1;
        if !measuring {
            self.visible = range.clone();
            if range != self.published {
                self.published = range.clone();
                cx.emit(TableEvent::VisibleRows(self.model.hashes(range)));
            }
        }
        out
    }

    pub fn set_filter(&mut self, filter: super::filter::Filter, cx: &mut Context<Self>) {
        let store = self.store.clone();
        self.model.set_filter(&store.read().unwrap(), filter);
        cx.emit(TableEvent::SelectionChanged);
        cx.notify();
    }

    /// Placeholder rows while the first poll is in flight (E4.6): one pulsing bar per visible
    /// column, so the layout doesn't jump when the rows arrive.
    fn skeleton(&self, p: &Palette) -> impl IntoElement {
        use gpui::{Animation, AnimationExt, pulsating_between};
        let mut rows = div()
            .id("table-skeleton")
            .debug_selector(|| "table-skeleton".into())
            .flex()
            .flex_col();
        for i in 0..14 {
            let mut row = div()
                .flex()
                .items_center()
                .h(px(self.row_height))
                .border_b_1()
                .border_color(p.divider);
            for (k, c) in self.layout.visible().enumerate() {
                // Vary the bar lengths a little so it reads as rows, not stripes.
                let frac = 0.35 + 0.4 * (((i * 7 + k * 3) % 5) as f32 / 4.0);
                row = row.child(
                    div().w(px(c.width)).flex_none().px(px(CELL_PAD)).child(
                        div()
                            .h(px(8.))
                            .w(relative(frac))
                            .rounded(px(4.))
                            .bg(p.track),
                    ),
                );
            }
            rows = rows.child(row);
        }
        rows.with_animation(
            "skeleton-pulse",
            Animation::new(std::time::Duration::from_millis(1400))
                .repeat()
                .with_easing(pulsating_between(0.35, 0.9)),
            |el, t| el.opacity(t),
        )
    }

    fn empty_state(&self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let filtered = self.phase == Phase::Ready
            && !self.model.filter().is_empty()
            && !self.store.read().unwrap().is_empty();
        if filtered {
            let link = p.accent_bright;
            return div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .p(px(24.))
                .text_size(px(12.))
                .child(
                    div()
                        .text_color(p.text_muted)
                        .child("No torrents match this filter."),
                )
                .child(
                    div()
                        .id("clear-filter")
                        .text_color(link)
                        .cursor_pointer()
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(TableEvent::ClearFilter)))
                        .child("Clear filter"),
                );
        }
        let (title, detail) = match self.phase {
            Phase::Disconnected => ("Not connected", "Waiting for rtorrent…"),
            Phase::Loading => ("Loading torrents…", ""),
            Phase::Ready => (
                "No torrents yet",
                "Add a .torrent file or a magnet link to get started.",
            ),
        };
        let hover = p.control_hover;
        let button = |id: &'static str, text: &'static str| {
            div()
                .id(id)
                .h(px(28.))
                .px(px(12.))
                .flex()
                .items_center()
                .rounded(px(6.))
                .border_1()
                .border_color(p.input_border)
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .child(text)
        };
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .p(px(24.))
            .text_size(px(12.))
            .child(
                div()
                    .text_color(p.text)
                    .font_weight(FontWeight::MEDIUM)
                    .child(title),
            )
            .child(div().text_color(p.text_muted).child(detail))
            .when(self.phase == Phase::Ready, |d| {
                d.child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .mt(px(8.))
                        .child(
                            button("empty-add", "Add torrent")
                                .on_click(cx.listener(|_, _, _, cx| cx.emit(TableEvent::AddFiles))),
                        )
                        .child(
                            button("empty-magnet", "Add magnet")
                                .on_click(cx.listener(|_, _, _, cx| cx.emit(TableEvent::AddLinks))),
                        ),
                )
            })
    }

    fn mouse_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if let Some((col, start_x, start_w)) = self.resizing {
            if ev.pressed_button != Some(MouseButton::Left) {
                self.resizing = None;
                cx.emit(TableEvent::LayoutChanged);
                return;
            }
            let w = start_w + f32::from(ev.position.x - start_x);
            self.layout.set_width(col, w);
            cx.notify();
        }
    }

    fn mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.resizing.take().is_some() {
            cx.emit(TableEvent::LayoutChanged);
        }
    }

    fn set_hovered(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if self.hovered == hovered {
            return;
        }
        self.hovered = hovered;
        let store = self.store.clone();
        self.model
            .set_frozen(&store.read().unwrap(), hovered && self.freeze_on_hover);
        cx.notify();
    }
}

impl Render for TorrentTable {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        if let Some(rows) = self.autoscroll
            && self.model.len() > 100
        {
            let max = (self.model.len() as f32 - 60.0) * self.row_height;
            self.scroll_offset = (self.scroll_offset + rows * self.row_height) % max;
            self.scroll
                .0
                .borrow()
                .base_handle
                .set_offset(gpui::point(px(0.), px(-self.scroll_offset)));
            window.request_animation_frame();
        }
        let total: f32 = self.layout.min_total_width();
        let count = self.model.len();
        let list = uniform_list("torrents", count, cx.processor(Self::render_rows))
            .flex_1()
            .w_full()
            .track_scroll(&self.scroll);
        let body: AnyElement = if count == 0 && self.phase == Phase::Loading {
            self.skeleton(&p).into_any_element()
        } else if count == 0 {
            self.empty_state(&p, cx).into_any_element()
        } else {
            list.into_any_element()
        };
        div()
            .id("torrent-table")
            .key_context(TABLE)
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .font_family(SANS)
            .bg(p.background)
            .on_action(cx.listener(|this, _: &SelectPrevious, _, cx| this.move_by(-1, false, cx)))
            .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.move_by(1, false, cx)))
            .on_action(cx.listener(|this, _: &ExtendPrevious, _, cx| this.move_by(-1, true, cx)))
            .on_action(cx.listener(|this, _: &ExtendNext, _, cx| this.move_by(1, true, cx)))
            .on_action(
                cx.listener(|this, _: &SelectPageUp, _, cx| this.move_by(-this.page(), false, cx)),
            )
            .on_action(
                cx.listener(|this, _: &SelectPageDown, _, cx| this.move_by(this.page(), false, cx)),
            )
            .on_action(
                cx.listener(|this, _: &SelectFirst, _, cx| this.move_by(isize::MIN / 2, false, cx)),
            )
            .on_action(
                cx.listener(|this, _: &SelectLast, _, cx| this.move_by(isize::MAX / 2, false, cx)),
            )
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| {
                this.model.select_all();
                this.select_changed(None, cx);
            }))
            .on_action(cx.listener(|this, _: &ClearSelection, _, cx| {
                this.clear_selection(cx);
            }))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| this.set_hovered(*hovered, cx)))
            .child(
                div()
                    .id("table-scroll-x")
                    .flex_1()
                    .overflow_x_scroll()
                    .track_scroll(&self.hscroll)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .h_full()
                            .min_w(px(total))
                            .w_full()
                            .child(self.header(&p, cx))
                            .child(
                                div()
                                    .id("torrent-list-body")
                                    .debug_selector(|| "torrent-list-body".into())
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_h_0()
                                    .capture_any_mouse_down(cx.listener(|this, _, _, _| {
                                        this.press = TablePress::Background;
                                    }))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, window, cx| {
                                            // A row's own mouse handler runs before the body bubbles.
                                            if this.press == TablePress::Background {
                                                window.focus(&this.focus, cx);
                                                this.clear_selection(cx);
                                            }
                                        }),
                                    )
                                    .child(body),
                            ),
                    ),
            )
            .children(self.menu.as_ref().map(|(m, _)| m.clone()))
    }
}

/// A name's colour (frame 2a): errored names are tinted, stopped and queued ones dimmed.
fn name_color(status: Status, p: &Palette) -> gpui::Hsla {
    match status {
        Status::Errored => crate::theme::mix(p.danger, p.text, 0.25),
        Status::Paused | Status::Queued | Status::Completed => p.text_muted,
        _ => p.text,
    }
}

fn text_for(selected: bool, p: &Palette) -> gpui::Hsla {
    if selected { p.accent_text } else { p.text }
}
