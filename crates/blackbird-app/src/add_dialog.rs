//! The Add dialog (plan E6.1, E6.2): `.torrent` files (picker, drop, command line) and
//! magnet links / URLs (pasted), with save path, category, start, file priorities and
//! "skip hash check" for data that already exists.

use std::path::PathBuf;

use blackbird_core::torrent::{Magnet, TorrentInfo, with_fast_resume};
use blackbird_core::{AddRequest, AddSource, InfoHash, format};
use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    IntoElement, ParentElement, Render, SharedString, Styled, Window, div, prelude::*, px,
    uniform_list,
};
use mkit::text_area::TextArea;
use mkit::text_field::TextField;
use rtorrent_rpc::cmd::{FilePriority, LoadOption};

use crate::actions::{FocusNext, FocusPrevious};
use crate::detail::tree::FileTree;
use crate::prompt::{CONTEXT, Cancel, Submit};
use crate::theme::palette;
use crate::ui::ButtonKind;
use crate::ui::{FocusOrder, checkbox, focus_ring, icon, mono, tab_stop};

/// One thing to add.
#[derive(Debug, Clone)]
pub enum AddItem {
    Torrent {
        path: Option<PathBuf>,
        bytes: Vec<u8>,
        info: TorrentInfo,
    },
    Uri {
        uri: String,
        magnet: Option<Magnet>,
    },
}

impl AddItem {
    pub fn hash(&self) -> Option<InfoHash> {
        match self {
            AddItem::Torrent { info, .. } => Some(info.hash),
            AddItem::Uri { magnet, .. } => magnet.as_ref().map(|m| m.hash),
        }
    }

    pub fn title(&self) -> String {
        match self {
            AddItem::Torrent { info, .. } => info.name.clone(),
            AddItem::Uri {
                magnet: Some(m), ..
            } => m.name.clone().unwrap_or_else(|| m.hash.to_string()),
            AddItem::Uri { uri, .. } => uri.clone(),
        }
    }
}

/// Read and parse `.torrent` files; unreadable ones come back as errors to show.
pub fn load_files(paths: &[PathBuf]) -> (Vec<AddItem>, Vec<String>) {
    let mut items = Vec::new();
    let mut errors = Vec::new();
    for p in paths {
        match std::fs::read(p).map_err(|e| e.to_string()).and_then(|b| {
            TorrentInfo::parse(&b)
                .map(|i| (b, i))
                .map_err(|e| e.to_string())
        }) {
            Ok((bytes, info)) => items.push(AddItem::Torrent {
                path: Some(p.clone()),
                bytes,
                info,
            }),
            Err(e) => errors.push(format!("{}: {e}", p.display())),
        }
    }
    (items, errors)
}

/// Parse pasted text: one magnet link or URL per line (E6.2).
pub fn parse_links(text: &str) -> (Vec<AddItem>, Vec<String>) {
    let mut items = Vec::new();
    let mut errors = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if line.starts_with("magnet:") {
            match Magnet::parse(line) {
                Ok(m) => items.push(AddItem::Uri {
                    uri: line.to_owned(),
                    magnet: Some(m),
                }),
                Err(e) => errors.push(format!("{line}: {e}")),
            }
        } else if line.starts_with("http://") || line.starts_with("https://") {
            items.push(AddItem::Uri {
                uri: line.to_owned(),
                magnet: None,
            });
        } else {
            errors.push(format!("{line}: not a magnet link or http(s) URL"));
        }
    }
    (items, errors)
}

pub enum AddEvent {
    /// The requests, and the local `.torrent` files they came from (E25.4 can trash them).
    Add(Vec<AddRequest>, Vec<PathBuf>),
    /// Add these trackers to torrents that are already in the client.
    MergeTrackers(Vec<(InfoHash, Vec<String>)>),
    Cancel,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Files,
    Links,
}

pub struct AddDialog {
    mode: Mode,
    items: Vec<AddItem>,
    errors: Vec<String>,
    links: Entity<TextArea>,
    save_path: Entity<TextField>,
    category: Entity<TextField>,
    categories: Vec<String>,
    category_paths: std::collections::BTreeMap<String, String>,
    start: bool,
    skip_check: bool,
    local: bool,
    /// Hashes already in the client.
    existing: Vec<InfoHash>,
    /// Priorities for the single torrent being added.
    priorities: Vec<FilePriority>,
    tree: FileTree,
    recent_paths: Vec<String>,
    queue: bool,
    top: bool,
    /// Trackers of torrents already in the client, for "merge trackers" (E6.1).
    existing_trackers: std::collections::HashMap<InfoHash, Vec<String>>,
    /// Duplicates with trackers the client doesn't have yet.
    merge: Vec<(InfoHash, Vec<String>)>,
    keys: FocusOrder,
    focus: FocusHandle,
}

impl EventEmitter<AddEvent> for AddDialog {}

impl Focusable for AddDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

pub struct AddContext {
    pub categories: Vec<String>,
    pub category_paths: std::collections::BTreeMap<String, String>,
    pub existing: Vec<InfoHash>,
    pub local: bool,
    pub default_category: Option<String>,
    /// Most recent first.
    pub recent_paths: Vec<String>,
    pub start: bool,
    /// The queue is on, so "Add to top of queue" applies (E10.1).
    pub queue: bool,
    pub existing_trackers: std::collections::HashMap<InfoHash, Vec<String>>,
}

impl AddDialog {
    pub fn new(
        mode: Mode,
        items: Vec<AddItem>,
        errors: Vec<String>,
        ctx: AddContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let clipboard = cx
            .read_from_clipboard()
            .and_then(|c| c.text())
            .filter(|t| t.trim_start().starts_with("magnet:"));
        let links = cx.new(|cx| {
            let mut a =
                TextArea::new(cx).with_placeholder("One magnet link or http(s) URL per line");
            if let Some(t) = clipboard {
                a.set_value(t, cx);
            }
            a
        });
        let category_name = ctx.default_category.clone().unwrap_or_default();
        let initial_path = ctx
            .category_paths
            .get(&category_name)
            .cloned()
            .unwrap_or_default();
        let save_path = cx.new(|cx| {
            let mut f = TextField::new(cx).with_placeholder("rtorrent's default directory");
            f.set_value(initial_path, cx);
            f
        });
        let category = cx.new(|cx| {
            let mut f = TextField::new(cx).with_placeholder("none");
            f.set_value(category_name, cx);
            f
        });
        let priorities = match items.as_slice() {
            [AddItem::Torrent { info, .. }] => vec![FilePriority::Normal; info.files.len()],
            _ => Vec::new(),
        };
        let tree = match items.as_slice() {
            [AddItem::Torrent { info, .. }] => file_tree(info, &priorities, None),
            _ => FileTree::default(),
        };
        match mode {
            Mode::Links => window.focus(&links.focus_handle(cx), cx),
            Mode::Files => window.focus(&save_path.focus_handle(cx), cx),
        }
        AddDialog {
            mode,
            items,
            errors,
            links,
            save_path,
            category,
            categories: ctx.categories,
            category_paths: ctx.category_paths,
            start: ctx.start,
            skip_check: false,
            local: ctx.local,
            existing: ctx.existing,
            priorities,
            tree,
            recent_paths: ctx.recent_paths,
            queue: ctx.queue,
            top: false,
            existing_trackers: ctx.existing_trackers,
            merge: Vec::new(),
            keys: FocusOrder::default(),
            focus: cx.focus_handle(),
        }
    }

    /// Items to add right now (links are parsed from the text area).
    fn current_items(&self, cx: &App) -> (Vec<AddItem>, Vec<String>) {
        match self.mode {
            Mode::Files => (self.items.clone(), self.errors.clone()),
            Mode::Links => parse_links(self.links.read(cx).text()),
        }
    }

    /// File priorities and pending tracker merges (tests).
    #[doc(hidden)]
    pub fn debug_state(&self) -> (Vec<FilePriority>, usize) {
        (self.priorities.clone(), self.merge.len())
    }

    /// For each duplicate .torrent, its trackers that the existing torrent lacks.
    fn new_trackers(&self, items: &[AddItem]) -> Vec<(InfoHash, Vec<String>)> {
        items
            .iter()
            .filter_map(|item| {
                let AddItem::Torrent { info, .. } = item else {
                    return None;
                };
                let have = self.existing_trackers.get(&info.hash)?;
                let new: Vec<String> = info
                    .trackers
                    .iter()
                    .filter(|t| !have.contains(t))
                    .cloned()
                    .collect();
                (!new.is_empty()).then_some((info.hash, new))
            })
            .collect()
    }

    fn set_category(&mut self, name: String, cx: &mut Context<Self>) {
        // Follow the category's default save path unless the user typed their own.
        let current_path = self.save_path.read(cx).text().to_owned();
        let old_cat = self.category.read(cx).text().to_owned();
        let old_default = self
            .category_paths
            .get(&old_cat)
            .cloned()
            .unwrap_or_default();
        if current_path.is_empty() || current_path == old_default {
            let new_path = self.category_paths.get(&name).cloned().unwrap_or_default();
            self.save_path.update(cx, |f, cx| f.set_value(new_path, cx));
        }
        self.category.update(cx, |f, cx| f.set_value(name, cx));
        cx.notify();
    }

    /// Whether every file of the single torrent already exists at the save path.
    fn data_exists(&self, cx: &App) -> bool {
        let dir = self.save_path.read(cx).text().trim().to_owned();
        match (self.local, self.items.as_slice()) {
            (true, [AddItem::Torrent { bytes, info, .. }]) if !dir.is_empty() => {
                with_fast_resume(bytes, info, std::path::Path::new(&dir)).is_some()
            }
            _ => false,
        }
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let (items, errors) = self.current_items(cx);
        if items.is_empty() {
            self.errors = if errors.is_empty() {
                vec!["Nothing to add".into()]
            } else {
                errors
            };
            cx.notify();
            return;
        }
        let dir = self.save_path.read(cx).text().trim().to_owned();
        let category = self.category.read(cx).text().trim().to_owned();
        let added_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let mut options = vec![LoadOption::Custom("addtime".into(), added_at.to_string())];
        if !dir.is_empty() {
            options.push(LoadOption::Directory(dir.clone()));
        }
        if !category.is_empty() {
            options.push(LoadOption::Label(category));
        }
        if self.queue && self.top {
            // Position 0 sorts first; the engine renumbers the queue afterwards.
            options.push(LoadOption::Custom(
                blackbird_core::queue::POSITION_KEY.into(),
                "0".into(),
            ));
        }
        let single = items.len() == 1;
        let sources: Vec<PathBuf> = items
            .iter()
            .filter_map(|i| match i {
                AddItem::Torrent { path: Some(p), .. } => Some(p.clone()),
                _ => None,
            })
            .collect();
        let requests = items
            .into_iter()
            .filter(|i| i.hash().is_none_or(|h| !self.existing.contains(&h)))
            .map(|item| match item {
                AddItem::Torrent { bytes, info, .. } => {
                    let bytes = if self.skip_check && self.local && !dir.is_empty() {
                        with_fast_resume(&bytes, &info, std::path::Path::new(&dir)).unwrap_or(bytes)
                    } else {
                        bytes
                    };
                    AddRequest {
                        source: AddSource::Torrent {
                            bytes,
                            hash: info.hash,
                        },
                        start: self.start,
                        options: options.clone(),
                        priorities: if single {
                            self.priorities.clone()
                        } else {
                            Vec::new()
                        },
                    }
                }
                AddItem::Uri { uri, magnet } => AddRequest {
                    source: AddSource::Uri {
                        uri,
                        hash: magnet.map(|m| m.hash),
                    },
                    start: self.start,
                    options: options.clone(),
                    priorities: Vec::new(),
                },
            })
            .collect::<Vec<_>>();
        if requests.is_empty() {
            // Every item is a duplicate: offer the trackers the client doesn't have yet.
            self.merge = self.new_trackers(&self.current_items(cx).0);
            let n: usize = self.merge.iter().map(|(_, t)| t.len()).sum();
            self.errors = vec![if n > 0 {
                format!(
                    "Already added. The file lists {n} tracker{} the client doesn't have.",
                    if n == 1 { "" } else { "s" }
                )
            } else {
                "Already added".into()
            }];
            cx.notify();
            return;
        }
        cx.emit(AddEvent::Add(requests, sources));
    }

    /// Rebuild the file tree after priorities changed, keeping collapsed folders.
    fn rebuild_tree(&mut self) {
        if let [AddItem::Torrent { info, .. }] = self.items.as_slice() {
            self.tree = file_tree(info, &self.priorities, Some(&self.tree));
        }
    }

    /// Set every file under a tree node to `priority`.
    fn set_node_priority(&mut self, node: usize, priority: FilePriority) {
        for i in self.tree.file_indices(&[node]) {
            if let Some(p) = self.priorities.get_mut(i) {
                *p = priority;
            }
        }
        self.rebuild_tree();
    }

    /// The file tree (E6.1): folders toggle open, and a folder's checkbox and priority apply
    /// to everything inside it.
    fn files_list(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let [AddItem::Torrent { info, .. }] = self.items.as_slice() else {
            return None;
        };
        if !info.multi_file {
            return None;
        }
        let p = palette(cx);
        let count = info.files.len();
        let rows = self.tree.len();
        let list = uniform_list(
            "add-files",
            rows,
            cx.processor(
                move |this: &mut Self, range: std::ops::Range<usize>, _, cx| {
                    let p = palette(cx);
                    range
                        .filter_map(|row| {
                            let (node, n) = this.tree.row(row)?;
                            let n = n.clone();
                            let folder = n.is_folder();
                            let expanded = this.tree.is_expanded(node);
                            let label = match n.priority {
                                Some(FilePriority::Skip) => "Skip",
                                Some(FilePriority::Normal) => "Normal",
                                Some(FilePriority::High) => "High",
                                None => "Mixed",
                            };
                            let skip = n.priority == Some(FilePriority::Skip);
                            Some(
                                div()
                                    .id(("add-file", row))
                                    .w_full()
                                    .h(px(24.))
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .px(px(6.))
                                    .pl(px(6. + n.depth as f32 * 16.))
                                    .child(
                                        div()
                                            .id(("add-file-toggle", row))
                                            .debug_selector(move || {
                                                format!("add-file-toggle-{row}")
                                            })
                                            .size(px(14.))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .when(folder, |d| {
                                                d.cursor_pointer().on_click(cx.listener(
                                                    move |this, _, _, cx| {
                                                        this.tree.toggle(node);
                                                        cx.notify();
                                                    },
                                                ))
                                            })
                                            .when(folder, |d| {
                                                d.child(icon(
                                                    if expanded {
                                                        "chevron-down"
                                                    } else {
                                                        "chevron-right"
                                                    },
                                                    12.,
                                                    p.text_muted,
                                                ))
                                            }),
                                    )
                                    .child(
                                        checkbox(("add-file-check", row), !skip, &p)
                                            .debug_selector(move || format!("add-file-check-{row}"))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                let to = if skip {
                                                    FilePriority::Normal
                                                } else {
                                                    FilePriority::Skip
                                                };
                                                this.set_node_priority(node, to);
                                                cx.notify();
                                            })),
                                    )
                                    .child(icon(
                                        if folder { "folder" } else { "file" },
                                        13.,
                                        p.text_muted,
                                    ))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .text_color(if skip { p.text_dim } else { p.text })
                                            .child(n.name.clone()),
                                    )
                                    .child(
                                        mono(div())
                                            .w(px(80.))
                                            .text_right()
                                            .text_color(p.text_muted)
                                            .child(format::bytes(n.size)),
                                    )
                                    .child(
                                        div()
                                            .id(("add-file-pri", row))
                                            .w(px(56.))
                                            .text_color(p.accent_bright)
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                let to = match this.tree.nodes[node].priority {
                                                    Some(FilePriority::Normal) => {
                                                        FilePriority::High
                                                    }
                                                    Some(FilePriority::High) => FilePriority::Skip,
                                                    _ => FilePriority::Normal,
                                                };
                                                this.set_node_priority(node, to);
                                                cx.notify();
                                            }))
                                            .child(label),
                                    )
                                    .into_any_element(),
                            )
                        })
                        .collect()
                },
            ),
        );
        let wanted = self
            .priorities
            .iter()
            .filter(|p| **p != FilePriority::Skip)
            .count();
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .child(format!("Files ({wanted} of {count} selected)")),
                )
                .child(
                    div()
                        .h(px(180.))
                        .border_1()
                        .border_color(p.border)
                        .rounded(px(4.))
                        .child(list.size_full()),
                )
                .into_any_element(),
        )
    }
}

/// The add dialog's tree: rtorrent-shaped rows from the .torrent's file list.
fn file_tree(
    info: &blackbird_core::torrent::TorrentInfo,
    priorities: &[FilePriority],
    prev: Option<&FileTree>,
) -> FileTree {
    let rows: Vec<blackbird_core::rows::FileRow> = info
        .files
        .iter()
        .zip(priorities)
        .map(|(f, p)| blackbird_core::rows::FileRow {
            path: f.path.clone(),
            size_bytes: f.length,
            size_chunks: 0,
            completed_chunks: 0,
            priority: *p as i64,
        })
        .collect();
    FileTree::build(&rows, prev)
}

impl Render for AddDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let hover = p.control_hover;
        // Tab order, in visual order (E11.3).
        let data_exists = self.data_exists(cx);
        self.keys.begin();
        if self.mode == Mode::Links {
            self.keys.push(self.links.focus_handle(cx));
        }
        self.keys.push(self.save_path.focus_handle(cx));
        let recent_h: Vec<FocusHandle> = (0..self.recent_paths.len().min(6))
            .map(|k| self.keys.handle(format!("recent-{k}"), cx))
            .collect();
        self.keys.push(self.category.focus_handle(cx));
        let chip_names: Vec<String> = self
            .categories
            .iter()
            .filter(|c| !c.is_empty())
            .take(12)
            .cloned()
            .collect();
        let chip_h: Vec<FocusHandle> = chip_names
            .iter()
            .map(|c| self.keys.handle(format!("chip-{c}"), cx))
            .collect();
        let start_h = self.keys.handle("start", cx);
        let top_h = self.queue.then(|| self.keys.handle("top", cx));
        let skip_h = (self.mode == Mode::Files && self.items.len() == 1 && data_exists)
            .then(|| self.keys.handle("skip", cx));
        let cancel_h = self.keys.handle("cancel", cx);
        let merge_h = (!self.merge.is_empty()).then(|| self.keys.handle("merge", cx));
        let add_h = self.keys.handle("add", cx);
        let button = |id: &'static str, text: &'static str, primary: bool| {
            crate::ui::dialog_button(
                id,
                text,
                if primary {
                    ButtonKind::Primary
                } else {
                    ButtonKind::Secondary
                },
                &p,
            )
        };
        let field = |name: &'static str, input: AnyElement| {
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(div().font_weight(FontWeight::MEDIUM).child(name))
                .child(input)
        };
        let title: SharedString = match (self.mode, self.items.len()) {
            (Mode::Links, _) => "Add magnet links".into(),
            (Mode::Files, 1) => "Add torrent".into(),
            (Mode::Files, n) => format!("Add {n} torrents").into(),
        };
        // Summary of what will be added.
        let mut summary = div().flex().flex_col().gap(px(2.));
        if self.mode == Mode::Files {
            for item in self.items.iter().take(8) {
                let dup = item.hash().is_some_and(|h| self.existing.contains(&h));
                let detail = match item {
                    AddItem::Torrent { info, .. } => format!(
                        "{} · {} file{}",
                        format::bytes(info.total),
                        info.files.len(),
                        if info.files.len() == 1 { "" } else { "s" }
                    ),
                    AddItem::Uri { .. } => String::new(),
                };
                summary = summary.child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex_1()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(item.title()),
                        )
                        .child(
                            mono(div())
                                .text_color(p.text_muted)
                                .text_size(px(11.))
                                .child(detail),
                        )
                        .when(dup, |d| {
                            d.child(div().text_color(p.warning).child("Already added"))
                        }),
                );
            }
            if self.items.len() > 8 {
                summary = summary.child(
                    div()
                        .text_color(p.text_muted)
                        .child(format!("…and {} more", self.items.len() - 8)),
                );
            }
        }
        let mut chips = div().flex().flex_wrap().gap(px(4.));
        for (c, h) in chip_names.iter().zip(&chip_h) {
            let name = c.clone();
            chips = chips.child(
                focus_ring(div().id(SharedString::from(format!("chip-{c}"))), h, &p)
                    .px(px(8.))
                    .py(px(2.))
                    .rounded_full()
                    .border_1()
                    .border_color(p.input_border)
                    .text_size(px(11.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.set_category(name.clone(), cx)),
                    )
                    .child(c.clone()),
            );
        }
        let files = self.files_list(cx);
        div()
            .id("add-backdrop")
            .key_context(CONTEXT)
            .on_action(cx.listener(|this, _: &Submit, window, cx| {
                if this.keys.is_focused("cancel", window) {
                    cx.emit(AddEvent::Cancel)
                } else if this.keys.is_focused("merge", window) {
                    let merge = std::mem::take(&mut this.merge);
                    cx.emit(AddEvent::MergeTrackers(merge));
                } else {
                    this.submit(cx)
                }
            }))
            .on_action(cx.listener(|_, _: &Cancel, _, cx| cx.emit(AddEvent::Cancel)))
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
                    .id("add-dialog")
                    .w(px(600.))
                    .max_h(px(720.))
                    .overflow_y_scroll()
                    .p(px(20.))
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .rounded(px(10.))
                    .bg(p.hover)
                    .shadow_lg()
                    .border_1()
                    .border_color(p.border)
                    .text_color(p.text)
                    .child(div().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).child(title))
                    .when(self.mode == Mode::Links, |d| d.child(div().h(px(110.)).child(self.links.clone())))
                    .child(summary)
                    .children(files)
                    .child(field("Save path", self.save_path.clone().into_any_element()))
                    .when(!self.recent_paths.is_empty(), |d| {
                        let mut recent = div().flex().flex_wrap().gap(px(4.)).items_center().child(div().text_size(px(11.)).text_color(p.text_muted).child("Recent:"));
                        for (k, path) in self.recent_paths.iter().take(6).enumerate() {
                            let value = path.clone();
                            recent = recent.child(
                                focus_ring(div().id(("recent-path", k)), &recent_h[k], &p)
                                    .px(px(8.))
                                    .py(px(2.))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(p.input_border)
                                    .text_size(px(11.))
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(hover))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.save_path.update(cx, |f, cx| f.set_value(value.clone(), cx));
                                        cx.notify();
                                    }))
                                    .child(path.clone()),
                            );
                        }
                        d.child(recent)
                    })
                    .child(field("Category", self.category.clone().into_any_element()))
                    .child(chips)
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(16.))
                            .child(
                                focus_ring(div().id("opt-start"), &start_h, &p)
                                    .flex()
                                    .gap(px(6.))
                                    .items_center()
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.start = !this.start;
                                        cx.notify();
                                    }))
                                    .child(checkbox("opt-start-box", self.start, &p))
                                    .child("Start immediately"),
                            )
                            .when(self.queue, |d| {
                                d.child(
                                    tab_stop(div().id("opt-top"), top_h.as_ref(), &p)
                                        .flex()
                                        .gap(px(6.))
                                        .items_center()
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.top = !this.top;
                                            cx.notify();
                                        }))
                                        .child(checkbox("opt-top-box", self.top, &p))
                                        .child("Add to top of queue"),
                                )
                            })
                            .when(self.mode == Mode::Files && self.items.len() == 1, |d| {
                                d.child(
                                    tab_stop(div().id("opt-skip"), skip_h.as_ref(), &p)
                                        .flex()
                                        .gap(px(6.))
                                        .items_center()
                                        .when(data_exists, |d| {
                                            d.cursor_pointer().on_click(cx.listener(|this, _, _, cx| {
                                                this.skip_check = !this.skip_check;
                                                cx.notify();
                                            }))
                                        })
                                        .when(!data_exists, |d| d.opacity(0.5))
                                        .child(checkbox("opt-skip-box", self.skip_check && data_exists, &p))
                                        .child(if data_exists { "Skip hash check (files already here)" } else { "Skip hash check (only when the files already exist locally)" }),
                                )
                            }),
                    )
                    .children(self.errors.iter().take(5).map(|e| div().text_color(p.danger).text_size(px(12.)).child(e.clone())))
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.))
                            .mx(px(-20.))
                            .mb(px(-20.))
                            .mt(px(4.))
                            .px(px(20.))
                            .py(px(12.))
                            .border_t_1()
                            .border_color(p.border)
                            .bg(p.surface)
                            .rounded_b(px(10.))
                            .child(focus_ring(button("add-cancel", "Cancel", false), &cancel_h, &p).on_click(cx.listener(|_, _, _, cx| cx.emit(AddEvent::Cancel))))
                            .when(!self.merge.is_empty(), |d| {
                                d.child(tab_stop(button("add-merge", "Merge trackers", false), merge_h.as_ref(), &p).on_click(cx.listener(|this, _, _, cx| {
                                    let merge = std::mem::take(&mut this.merge);
                                    cx.emit(AddEvent::MergeTrackers(merge));
                                })))
                            })
                            .child(focus_ring(button("add-ok", "Add", true), &add_h, &p).on_click(cx.listener(|this, _, _, cx| this.submit(cx)))),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_parsing() {
        let (items, errors) = parse_links(
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=a\n\n https://x/y.torrent \nftp://no\nmagnet:?dn=bad",
        );
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].title(), "a");
        assert!(items[0].hash().is_some() && items[1].hash().is_none());
        assert_eq!(errors.len(), 2);
    }
}
