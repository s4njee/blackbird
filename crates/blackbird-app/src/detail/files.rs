//! Files tab (plan E7.4, frame 2a in E24.5): a virtualized checkbox tree (checked
//! downloads, unchecked skips), priorities from the context menu, and open/reveal.

use std::ops::Range;

use blackbird_core::{Action, format};
use gpui::{
    AnyElement, Context, IntoElement, MouseButton, MouseDownEvent, ParentElement, Styled, Window,
    div, prelude::*, px, uniform_list,
};
use mkit::context_menu::MenuItem;
use rtorrent_rpc::cmd::FilePriority;

use super::DetailPane;
use super::tree::Kind;
use crate::theme::{Palette, palette};
use crate::ui::{icon, numerals};

/// Frame 2a's file rows.
const FILE_ROW: f32 = 30.;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Check {
    On,
    Off,
    /// A folder whose files differ.
    Mixed,
}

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
        if let Some(media) = &self.media {
            return self.media_panel(media, p, cx).into_any_element();
        }
        let n = self.tree.len();
        let selected_file = if self.paths.any() && self.file_sel.len() == 1 {
            self.tree.nodes.iter().find_map(|node| match node.kind {
                Kind::File(i) if self.file_sel.contains(&node.path) => self
                    .files
                    .get(i)
                    .map(|file| (i, file.completed_chunks >= file.size_chunks)),
                _ => None,
            })
        } else {
            None
        };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .text_size(px(12.))
            .pt(px(6.))
            .child(
                uniform_list("files", n, cx.processor(Self::file_rows))
                    .flex_1()
                    .w_full()
                    .track_scroll(&self.file_scroll),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_between()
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
                    ))
                    .when_some(selected_file, |d, (index, complete)| {
                        d.child(if complete {
                            super::small_button("file-media", "MediaInfo", false, p)
                                .debug_selector(|| "file-media".into())
                                .on_click(
                                    cx.listener(move |this, _, _, cx| this.inspect_file(index, cx)),
                                )
                                .into_any_element()
                        } else {
                            div()
                                .child("MediaInfo available when complete")
                                .into_any_element()
                        })
                    }),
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
                    div().into_any_element()
                };
                // Frame 2a: a checkbox per file or folder. Checked downloads (Normal or
                // High), unchecked skips; High is in the context menu.
                let state = match node.priority {
                    Some(FilePriority::Skip) => Check::Off,
                    None => Check::Mixed,
                    _ => Check::On,
                };
                let high = node.priority == Some(FilePriority::High);
                let check = div()
                    .id(("file-check", row))
                    .debug_selector(move || format!("file-check-{row}"))
                    .size(px(15.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(4.))
                    .cursor_pointer()
                    .map(|d| match state {
                        Check::On => {
                            d.bg(p.accent_fill)
                                .child(icon("check", 11., p.text_on_accent))
                        }
                        Check::Mixed => d
                            .bg(p.accent_fill)
                            .child(div().w(px(7.)).h(px(2.)).bg(p.text_on_accent)),
                        Check::Off => d.border_1().border_color(p.input_border),
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            let to = if state == Check::Off {
                                FilePriority::Normal
                            } else {
                                FilePriority::Skip
                            };
                            this.set_priority(&[index], to, cx);
                        }),
                    );
                let tip: gpui::SharedString = format!(
                    "{} done · {} left · {}",
                    format::percent(self.tree.nodes[index].progress()),
                    format::bytes(self.tree.nodes[index].remaining()),
                    priority_label(node.priority)
                )
                .into();
                let name = div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .pl(px(node.depth as f32 * 16.))
                    .child(check)
                    .child(toggle)
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(node.name.clone()),
                    )
                    .when(high, |d| {
                        d.child(
                            div()
                                .flex_none()
                                .px(px(5.))
                                .rounded(px(6.))
                                .bg(p.accent)
                                .text_size(px(10.))
                                .text_color(p.accent_text)
                                .child("High"),
                        )
                    });
                let r = div()
                    .id(("file", row))
                    .debug_selector(move || format!("file-row-{row}"))
                    .w_full()
                    .flex()
                    .h(px(FILE_ROW))
                    .items_center()
                    .gap(px(8.))
                    .px(px(16.))
                    .border_b_1()
                    .border_color(p.divider)
                    .when(state == Check::Off, |d| d.text_color(p.text_dim))
                    .when(selected, |d| d.bg(p.accent).text_color(p.accent_text))
                    .tooltip(move |_, cx| cx.new(|_| crate::ui::TooltipView(tip.clone())).into())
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
                    .child(
                        numerals(div())
                            .flex_none()
                            .text_color(p.text_muted)
                            .child(format::bytes(self.tree.nodes[index].size)),
                    );
                Some(r.into_any_element())
            })
            .collect()
    }

    /// Set the priority of every file under `nodes` (the checkbox).
    fn set_priority(&mut self, nodes: &[usize], to: FilePriority, cx: &mut Context<Self>) {
        let files = self.tree.file_indices(nodes);
        self.set_files_priority(&files, to);
        cx.notify();
    }

    fn set_files_priority(&mut self, files: &[usize], to: FilePriority) {
        self.send(Action::FilePriorities(
            files.iter().map(|&i| (i, to)).collect(),
        ));
        // Optimistic: show the change until the next poll.
        for &i in files {
            if let Some(f) = self.files.get_mut(i) {
                f.priority = to as i64;
            }
        }
        self.tree = super::tree::FileTree::build(&self.files, Some(&self.tree));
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
        if self.paths.any() {
            if single_file {
                items.push(MenuItem::new("open", "Open file"));
                let complete = files
                    .first()
                    .and_then(|&i| self.files.get(i))
                    .is_some_and(|file| file.completed_chunks >= file.size_chunks);
                let label = if complete {
                    "MediaInfo"
                } else {
                    "MediaInfo (finish downloading first)"
                };
                items.push(MenuItem::new("media-info", label).disabled(!complete));
            }
            items.push(MenuItem::new("reveal", "Show in folder"));
            if files.iter().any(|&i| {
                self.files.get(i).is_some_and(|f| {
                    let path = f.path.to_ascii_lowercase();
                    path.ends_with(".zip")
                        || path.ends_with(".rar")
                        || path.rsplit_once(".r").is_some_and(|(_, digits)| {
                            digits.len() == 2 && digits.bytes().all(|c| c.is_ascii_digit())
                        })
                })
            }) {
                items.push(MenuItem::new("extract", "Extract now"));
            }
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
                this.set_files_priority(&files, pr);
                cx.notify();
                return;
            }
            if id == "extract" {
                if let Some(hash) = this.focused {
                    cx.emit(super::DetailEvent::Extract(hash, files.clone()));
                }
                return;
            }
            if id == "media-info" {
                if let [index] = files.as_slice() {
                    this.inspect_file(*index, cx);
                }
                return;
            }
            let Some(&node) = nodes.first() else { return };
            let full = this.full_path(node);
            let local = this.paths.to_local(&full);
            match (id.as_str(), local) {
                ("open", Some(l)) => cx.open_with_system(&l),
                ("reveal", Some(l)) => cx.reveal_path(&l),
                ("open" | "reveal", None) => cx.emit(super::DetailEvent::Toast(
                    format!("{full} isn't on this machine"),
                    true,
                )),
                ("copy", _) => this.copy(full, cx),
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
