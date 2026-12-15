//! The source list (plan E24.2, frame 2a): a full-height sidebar with Servers, Library,
//! Labels and, collapsed at the bottom, the v1 Trackers filters, over a disk footer.

use gpui::prelude::*;
use gpui::{
    AnyElement, Context, FontWeight, Hsla, MouseButton, MouseDownEvent, SharedString, div, px,
    relative,
};

use super::{Shell, TorrentDrag};
use crate::table::filter::{StatusFilter, TrackerFilter};
use crate::theme::Palette;
use crate::ui::{dot, icon, label_color, numerals};

/// Source list rows (frame 2a).
const ROW_H: f32 = 30.;

impl Shell {
    pub(super) fn source_list(&self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let facets = self.table.read(cx).model.facets().clone();
        let filter = self.state.filter.clone();

        // Servers (E25.1): the one in front, then those connected in the background; click
        // one to bring it to the front.
        let mut servers = section(p, "Servers");
        let rows = self.server_rows();
        if rows.is_empty() {
            servers = servers.child(
                row(p, "srv-none", false)
                    .child(dot(p.text_dim))
                    .child(name("Not connected"))
                    .on_click(
                        cx.listener(|this, _, window, cx| this.show_connection_dialog(window, cx)),
                    ),
            );
        }
        for r in rows {
            let id = format!("srv-{}", r.name);
            let key = r.name.clone();
            let mut entry = if r.active {
                row(p, &id, true)
            } else {
                self.entry(p, &id, false)
                    .on_click(cx.listener(move |this, _, _, cx| this.switch_server(&key, cx)))
            };
            entry = entry
                .child(dot(if r.connected { p.success } else { p.text_dim }))
                .child(name(r.name.clone()))
                .child(if r.connected {
                    count(r.torrents as u32, r.active, p).into_any_element()
                } else {
                    div()
                        .text_size(px(11.))
                        .text_color(p.text_dim)
                        .child("offline")
                        .into_any_element()
                });
            servers = servers.child(entry);
        }

        // Library: the canonical statuses grouped as plan §4.5 does.
        let all_selected = filter.status.is_none();
        let mut library = section(p, "Library").child(
            self.entry(p, "st-all", all_selected)
                .child(glyph("target", all_selected, p))
                .child(name("All torrents"))
                .child(count(facets.all, all_selected, p))
                .on_click(cx.listener(|this, _, _, cx| this.toggle_status(None, cx))),
        );
        for sf in StatusFilter::ALL {
            let selected = filter.status == Some(sf);
            let n = facets.status.get(&sf).copied().unwrap_or(0);
            library = library.child(
                self.entry(p, &format!("st-{sf:?}"), selected)
                    .child(glyph(sf.icon(), selected, p))
                    .child(name(sf.label()))
                    .child(count(n, selected, p))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_status(Some(sf), cx))),
            );
        }

        // Labels (rtorrent's custom1, which v1 calls categories), with the web's colours.
        let mut labels = section(p, "Labels");
        for (cat, n) in facets.categories {
            let selected = filter.category.as_deref() == Some(cat.as_str());
            let text: SharedString = if cat.is_empty() {
                "Unlabeled".into()
            } else {
                cat.clone().into()
            };
            let (key, menu_key, drop_key) = (cat.clone(), cat.clone(), cat.clone());
            let accent = p.accent_bright;
            labels = labels.child(
                self.entry(p, &format!("cat-{cat}"), selected)
                    .child(
                        div()
                            .w(px(12.))
                            .flex()
                            .justify_center()
                            .child(dot(label_color(&cat, p))),
                    )
                    .child(name(text))
                    .child(count(n, selected, p))
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.toggle_category(key.clone(), cx)),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            this.category_menu(menu_key.clone(), ev, window, cx)
                        }),
                    )
                    .drag_over::<TorrentDrag>(move |st, _, _, _| st.border_1().border_color(accent))
                    .on_drop(cx.listener(move |this, d: &TorrentDrag, _, cx| {
                        this.assign_category(d, drop_key.clone(), cx)
                    })),
            );
        }

        // Trackers: not in the design; kept from v1, collapsed unless one is selected.
        let open = self.state.trackers_open || filter.tracker.is_some();
        let mut trackers = div().flex().flex_col().gap(px(1.)).child(
            self.entry(p, "tr-toggle", false)
                .h(px(24.))
                .child(icon(
                    if open {
                        "chevron-down"
                    } else {
                        "chevron-right"
                    },
                    12.,
                    p.text_muted,
                ))
                .child(
                    div()
                        .flex_1()
                        .text_size(px(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text_muted)
                        .child("Trackers"),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.state.trackers_open = !this.state.trackers_open;
                    this.save_state();
                    cx.notify();
                })),
        );
        if open {
            if facets.failing > 0 {
                let selected = filter.tracker == Some(TrackerFilter::Failing);
                trackers = trackers.child(
                    self.entry(p, "tr-failing", selected)
                        .child(
                            div()
                                .w(px(12.))
                                .flex()
                                .justify_center()
                                .child(dot(p.danger)),
                        )
                        .child(name("All trackers failing"))
                        .child(count(facets.failing, selected, p))
                        .tooltip(|_, cx| {
                            cx.new(|_| {
                                crate::ui::TooltipView(
                                    "Every enabled tracker failed its last announce".into(),
                                )
                            })
                            .into()
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.toggle_tracker(TrackerFilter::Failing, cx)
                        })),
                );
            }
            for (group, n) in facets.trackers.into_iter().take(100) {
                let selected = filter.tracker == Some(TrackerFilter::Group(group.clone()));
                let text: SharedString = if group.is_empty() {
                    "No tracker".into()
                } else {
                    group.clone().into()
                };
                let key = group.clone();
                trackers = trackers.child(
                    self.entry(p, &format!("tr-{group}"), selected)
                        .child(glyph("globe", selected, p))
                        .child(name(text))
                        .child(count(n, selected, p))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_tracker(TrackerFilter::Group(key.clone()), cx)
                        })),
                );
            }
        }

        div()
            .id("sidebar")
            .w(px(self.state.sidebar_width))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .bg(p.sidebar)
            .text_color(p.text)
            .text_size(px(13.))
            .child(
                div()
                    .id("sidebar-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(10.))
                    .pt(px(12.))
                    .pb(px(8.))
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(servers)
                    .child(library)
                    .child(labels)
                    .child(trackers),
            )
            .children(self.disk_footer(p))
    }

    /// A clickable source-list row with its focus stop.
    fn entry(&self, p: &Palette, id: &str, selected: bool) -> gpui::Stateful<gpui::Div> {
        let stop = self.stops.get(id).cloned();
        let (ring, hover) = (p.focus, p.control_hover);
        row(p, id, selected)
            .when_some(stop, move |d, h| {
                d.track_focus(&h)
                    .focus_visible(move |s| s.border_2().border_color(ring))
            })
            .cursor_pointer()
            .when(!selected, move |d| d.hover(move |s| s.bg(hover)))
    }

    /// The default download disk, using the same cached sample as the space monitor.
    fn disk_footer(&self, p: &Palette) -> Option<AnyElement> {
        let dir = self.global.default_dir.clone();
        let (avail, total) = self.disk_space.meter(&self.profile.as_ref()?.name, &dir)?;
        let used = if total == 0 {
            0.
        } else {
            1. - avail as f32 / total as f32
        };
        Some(
            div()
                .id("disk-footer")
                .debug_selector(|| "disk-footer".into())
                .flex_none()
                .border_t_1()
                .border_color(p.border)
                .px(px(19.))
                .pt(px(10.))
                .pb(px(12.))
                .flex()
                .flex_col()
                .gap(px(7.))
                .text_size(px(11.))
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_color(p.text_muted)
                                .child(dir),
                        )
                        .child(
                            numerals(div())
                                .flex_none()
                                .text_color(p.text_muted)
                                .child(format!("{} free", blackbird_core::format::bytes(avail))),
                        ),
                )
                .child(
                    div().h(px(4.)).rounded(px(2.)).bg(p.track).child(
                        div()
                            .h_full()
                            .rounded(px(2.))
                            .w(relative(used.clamp(0., 1.)))
                            .bg(if used > 0.9 {
                                p.danger
                            } else {
                                p.accent_bright
                            }),
                    ),
                )
                .into_any_element(),
        )
    }
}

/// A section with its heading.
fn section(p: &Palette, title: &'static str) -> gpui::Div {
    div().flex().flex_col().gap(px(1.)).child(
        div()
            .px(px(9.))
            .pb(px(5.))
            .text_size(px(11.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(p.text_muted)
            .child(title),
    )
}

/// A 30 px row; selected rows get the accent tint and bright text.
fn row(p: &Palette, id: &str, selected: bool) -> gpui::Stateful<gpui::Div> {
    let selector = id.to_owned();
    div()
        .id(SharedString::from(id.to_owned()))
        .debug_selector(move || selector.clone())
        .flex()
        .items_center()
        .gap(px(9.))
        .h(px(ROW_H))
        .px(px(9.))
        .rounded(px(6.))
        .when(selected, |d| {
            d.bg(p.accent)
                .text_color(p.accent_text)
                .font_weight(FontWeight::MEDIUM)
        })
}

fn glyph(name: &'static str, selected: bool, p: &Palette) -> impl IntoElement {
    div().w(px(12.)).flex().justify_center().child(icon(
        name,
        11.,
        if selected {
            p.accent_bright
        } else {
            p.text_muted
        },
    ))
}

fn name(text: impl Into<SharedString>) -> gpui::Div {
    div()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .child(text.into())
}

fn count(n: u32, selected: bool, p: &Palette) -> gpui::Div {
    let color: Hsla = if selected {
        p.accent_text
    } else {
        p.text_muted
    };
    numerals(div())
        .flex_none()
        .text_size(px(11.))
        .text_color(color)
        .child(n.to_string())
}
