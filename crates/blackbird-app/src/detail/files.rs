//! Files tab (plan E7.4): a virtualized tree with priorities, bulk changes and open/reveal.

use std::ops::Range;

use blackbird_core::{Action, format};
use gpui::{
    AnyElement, Context, IntoElement, MouseButton, MouseDownEvent, ParentElement, Styled, Window,
    div, prelude::*, px, uniform_list,
};
use mkit::context_menu::MenuItem;
use rtorrent_rpc::cmd::FilePriority;

use super::tree::Kind;
use super::{DetailPane, ROW, cell, head, progress};
use crate::theme::{Palette, palette};
use crate::ui::{icon, numerals};

const SIZE_W: f32 = 90.;
const PROGRESS_W: f32 = 140.;
const PRIORITY_W: f32 = 80.;
const REMAINING_W: f32 = 90.;

fn priority_label(p: Option<FilePriority>) -> &'static str {
    match p {
        Some(FilePriority::Skip) => "Skip",
        Some(FilePriority::Normal) => "Normal",
        Some(FilePriority::High) => "High",
        None => "Mixed",
    }
}

impl DetailPane {
    pub(super) fn files_tab(&mut self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        if self.files_for != self.focused {
            return div()
                .p(px(12.))
                .text_color(p.text_muted)
                .child("Loading files…")
                .into_any_element();
        }
        let header = div()
            .flex()
            .flex_none()
            .h(px(ROW))
            .items_center()
            .border_b_1()
            .border_color(p.border)
            .child(head("Name", None, false, p))
            .child(head("Size", Some(SIZE_W), true, p))
            .child(head("Progress", Some(PROGRESS_W), false, p))
            .child(head("Priority", Some(PRIORITY_W), false, p))
            .child(head("Remaining", Some(REMAINING_W), true, p));
        let n = self.tree.len();
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .text_size(px(12.))
            .child(header)
            .child(
                uniform_list("files", n, cx.processor(Self::file_rows))
                    .flex_1()
                    .w_full()
                    .track_scroll(&self.file_scroll),
            )
            .child(
                div()
                    .flex_none()
                    .px(px(8.))
                    .py(px(2.))
                    .border_t_1()
                    .border_color(p.border)
                    .text_size(px(11.))
                    .text_color(p.text_muted)
                    .child(format!(
                        "{} file{}{}",
                        self.files.len(),
                        if self.files.len() == 1 { "" } else { "s" },
                        if self.file_sel.is_empty() {
                            String::new()
                        } else {
                            format!(" · {} selected", self.file_sel.len())
                        }
                    )),
            )
            .into_any_element()
    }

    fn file_click(&mut self, row: usize, ev: &MouseDownEvent, cx: &mut Context<Self>) {
        let Some((_, node)) = self.tree.row(row) else {
            return;
        };
        let path = node.path.clone();
        if ev.modifiers.shift
            && let Some(anchor) = self.file_anchor
        {
            let (lo, hi) = (anchor.min(row), anchor.max(row));
            self.file_sel = (lo..=hi)
                .filter_map(|r| self.tree.row(r).map(|(_, n)| n.path.clone()))
                .collect();
        } else if ev.modifiers.secondary() {
            if !self.file_sel.remove(&path) {
                self.file_sel.insert(path);
            }
            self.file_anchor = Some(row);
        } else {
            self.file_sel = [path].into();
            self.file_anchor = Some(row);
        }
        cx.notify();
    }

    fn file_rows(
        &mut self,
        range: Range<usize>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let p = palette(cx);
        range
            .filter_map(|row| {
                let (index, node) = self.tree.row(row)?;
                let node = node.clone();
                let selected = self.file_sel.contains(&node.path);
                let skip = node.priority == Some(FilePriority::Skip);
                let expanded = self.tree.is_expanded(index);
                let toggle: AnyElement = if node.is_folder() {
                    div()
                        .id(("file-toggle", row))
                        .debug_selector(move || format!("file-toggle-{row}"))
                        .size(px(16.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.tree.toggle(index);
                                cx.notify();
                            }),
                        )
                        .child(icon(
                            if expanded {
                                "chevron-down"
                            } else {
                                "chevron-right"
                            },
                            12.,
                            p.text_muted,
                        ))
                        .into_any_element()
                } else {
                    div().w(px(16.)).into_any_element()
                };
                let color = if node.progress() >= 1.0 {
                    p.seeded
                } else {
                    p.accent_bright
                };
                let name = div()
                    .flex_1()
                    .min_w(px(120.))
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .pl(px(6. + node.depth as f32 * 16.))
                    .child(toggle)
                    .child(icon(
                        if node.is_folder() { "folder" } else { "file" },
                        13.,
                        p.text_muted,
                    ))
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(node.name.clone()),
                    );
                let r = div()
                    .id(("file", row))
                    .w_full()
                    .flex()
                    .h(px(ROW))
                    .items_center()
                    .when(row % 2 == 1, |d| d.bg(p.zebra))
                    .when(skip, |d| d.text_color(p.text_dim))
                    .when(selected, |d| d.bg(p.accent).text_color(p.accent_text))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                            this.file_click(row, ev, cx)
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            if !this.file_sel.contains(&node.path) {
                                this.file_sel = [node.path.clone()].into();
                                this.file_anchor = Some(row);
                            }
                            this.file_menu(ev, window, cx);
                        }),
                    )
                    .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                        if ev.click_count() == 2 && this.tree.nodes[index].is_folder() {
                            this.tree.toggle(index);
                            cx.notify();
                        }
                    }))
                    .child(name)
                    .child(numerals(cell(
                        format::bytes(self.tree.nodes[index].size),
                        Some(SIZE_W),
                        true,
                    )))
                    .child(progress(
                        self.tree.nodes[index].progress(),
                        color,
                        PROGRESS_W,
                        &p,
                    ))
                    .child(cell(
                        priority_label(self.tree.nodes[index].priority),
                        Some(PRIORITY_W),
                        false,
                    ))
                    .child(numerals(cell(
                        format::bytes(self.tree.nodes[index].remaining()),
                        Some(REMAINING_W),
                        true,
                    )));
                Some(r.into_any_element())
            })
            .collect()
    }

    /// Selected nodes (by index in the current tree).
    fn selected_nodes(&self) -> Vec<usize> {
        (0..self.tree.nodes.len())
            .filter(|&i| self.file_sel.contains(&self.tree.nodes[i].path))
            .collect()
    }

    fn file_menu(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let nodes = self.selected_nodes();
        let files = self.tree.file_indices(&nodes);
        let n = files.len();
        let many = if n > 1 {
            format!(" ({n} files)")
        } else {
            String::new()
        };
        let mut items = vec![
            MenuItem::new("prio:high", format!("High priority{many}")),
            MenuItem::new("prio:normal", format!("Normal priority{many}")),
            MenuItem::new("prio:skip", format!("Don't download{many}")),
        ];
        let single_file =
            nodes.len() == 1 && matches!(self.tree.nodes[nodes[0]].kind, Kind::File(_));
        if self.local_files {
            if single_file {
                items.push(MenuItem::new("open", "Open file"));
            }
            items.push(MenuItem::new("reveal", "Show in folder"));
        }
        items.push(MenuItem::new("copy", "Copy path"));
        self.open_menu(items, ev.position, window, cx, move |this, id, cx| {
            let prio = match id.as_str() {
                "prio:high" => Some(FilePriority::High),
                "prio:normal" => Some(FilePriority::Normal),
                "prio:skip" => Some(FilePriority::Skip),
                _ => None,
            };
            if let Some(pr) = prio {
                this.send(Action::FilePriorities(
                    files.iter().map(|&i| (i, pr)).collect(),
                ));
                // Optimistic: show the change until the next poll.
                for &i in &files {
                    if let Some(f) = this.files.get_mut(i) {
                        f.priority = pr as i64;
                    }
                }
                this.tree = super::tree::FileTree::build(&this.files, Some(&this.tree));
                return;
            }
            let Some(&node) = nodes.first() else { return };
            let full = this.full_path(node);
            match id.as_str() {
                "open" => cx.open_with_system(std::path::Path::new(&full)),
                "reveal" => cx.reveal_path(std::path::Path::new(&full)),
                "copy" => this.copy(full, cx),
                _ => {}
            }
        });
    }

    /// A node's path on disk. `d.directory` is the torrent's own folder for multi-file
    /// torrents and the containing folder for single-file ones; either way the file paths
    /// are relative to it.
    fn full_path(&self, node: usize) -> String {
        let store = self.store.read().unwrap();
        let dir = self
            .focused
            .and_then(|h| store.id(&h))
            .map(|r| store.cold(r).directory.to_string())
            .unwrap_or_default();
        format!(
            "{}/{}",
            dir.trim_end_matches('/'),
            self.tree.nodes[node].path
        )
    }
}
