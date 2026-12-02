//! Log tab (plan E7.6): the selected torrent's events (or the global log), filtered by level,
//! newest at the bottom, following new entries unless the user scrolled up.

use blackbird_core::format;
use blackbird_core::log::{Entry, Level};
use gpui::{Context, IntoElement, ParentElement, Styled, div, prelude::*, px};

use super::{DetailPane, small_button};
use crate::theme::Palette;
use crate::ui::mono;

fn rank(l: Level) -> u8 {
    match l {
        Level::Info => 0,
        Level::Warn => 1,
        Level::Error => 2,
    }
}

impl DetailPane {
    fn log_entries(&self) -> Vec<Entry> {
        let Some(e) = &self.engine else {
            return Vec::new();
        };
        let log = e.log.lock().unwrap();
        let min = rank(self.log_min);
        let keep = |e: &&Entry| rank(e.level) >= min;
        match (self.log_global, self.focused) {
            (true, _) => log.global().filter(keep).cloned().collect(),
            (false, Some(h)) => log.torrent(&h).filter(keep).cloned().collect(),
            (false, None) => Vec::new(),
        }
    }

    pub(super) fn log_tab(&mut self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let entries = self.log_entries();
        // Follow new entries while scrolled to the bottom (or not scrolled at all).
        if entries.len() != self.log_seen {
            let offset = self.log_scroll.offset().y;
            let max = self.log_scroll.max_offset().y;
            let at_bottom = self.log_seen == 0 || -offset >= max - gpui::px(24.);
            if at_bottom {
                self.log_scroll.scroll_to_bottom();
            }
            self.log_seen = entries.len();
        }
        let mut list = mono(div())
            .flex()
            .flex_col()
            .text_size(px(11.))
            .line_height(px(18.))
            .px(px(12.))
            .py(px(6.));
        if entries.is_empty() {
            list = list.child(div().text_color(p.text_muted).child(if self.log_global {
                "Nothing logged yet."
            } else {
                "Nothing logged for this torrent yet."
            }));
        }
        let names = self.log_global.then(|| self.store.read().unwrap());
        for e in &entries {
            let color = match e.level {
                Level::Info => p.text_muted,
                Level::Warn => p.warning,
                Level::Error => p.danger,
            };
            let who = names.as_ref().and_then(|s| {
                e.torrent
                    .and_then(|h| s.id(&h))
                    .map(|r| s.cold(r).name.to_string())
            });
            list = list.child(
                div()
                    .flex()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_none()
                            .text_color(p.text_dim)
                            .child(format::long_date(e.time)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .w(px(40.))
                            .text_color(color)
                            .child(e.level.label()),
                    )
                    .when_some(who, |d, w| {
                        d.child(
                            div()
                                .flex_none()
                                .max_w(px(220.))
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_color(p.text_muted)
                                .child(w),
                        )
                    })
                    .child(div().text_color(p.text).child(e.message.clone())),
            );
        }
        drop(names);
        let level_button =
            |id: &'static str, label: &'static str, level: Level, cx: &mut Context<Self>| {
                small_button(id, label, self.log_min == level, p).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.log_min = level;
                        this.log_seen = 0;
                        cx.notify();
                    },
                ))
            };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .px(px(8.))
                    .py(px(3.))
                    .border_b_1()
                    .border_color(p.border)
                    .child(level_button("log-all", "All", Level::Info, cx))
                    .child(level_button("log-warn", "Warnings", Level::Warn, cx))
                    .child(level_button("log-error", "Errors", Level::Error, cx))
                    .child(div().flex_1())
                    .child(
                        small_button("log-global", "Global log", self.log_global, p).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.log_global = !this.log_global;
                                this.log_seen = 0;
                                cx.notify();
                            }),
                        ),
                    )
                    .child(
                        small_button("log-copy", "Copy", false, p).on_click(cx.listener(
                            |this, _, _, cx| {
                                let text = this
                                    .log_entries()
                                    .iter()
                                    .map(|e| {
                                        format!(
                                            "{}  {:5}  {}",
                                            format::long_date(e.time),
                                            e.level.label(),
                                            e.message
                                        )
                                    })
                                    .collect::<Vec<_>>()
                                    .join("\n");
                                this.copy(text, cx);
                            },
                        )),
                    ),
            )
            .child(
                div()
                    .id("log-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.log_scroll)
                    .child(list),
            )
    }
}
