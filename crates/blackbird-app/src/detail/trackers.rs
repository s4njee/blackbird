//! Trackers tab (plan E7.5, frame 2a in E24.5): a card per tracker with its status, then
//! DHT and peer exchange; add, enable, disable and edit from the menu.

use blackbird_core::log::unix_now;
use blackbird_core::rows::TrackerRow;
use blackbird_core::{Action, format};
use gpui::{
    Context, Hsla, IntoElement, MouseButton, MouseDownEvent, ParentElement, SharedString, Styled,
    Window, div, prelude::*, px,
};
use mkit::context_menu::MenuItem;

use super::{DetailEvent, DetailPane, small_button};
use crate::theme::Palette;
use crate::ui::{dot, numerals};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackerState {
    Working,
    Updating,
    NotWorking,
    Disabled,
    NotContacted,
}

impl TrackerState {
    pub fn of(t: &TrackerRow) -> Self {
        match t {
            t if !t.enabled => TrackerState::Disabled,
            t if t.busy => TrackerState::Updating,
            // `t.failed_counter` counts failures since the last success.
            t if t.failures > 0 => TrackerState::NotWorking,
            t if t.successes > 0 => TrackerState::Working,
            _ => TrackerState::NotContacted,
        }
    }

    fn label(self) -> &'static str {
        match self {
            TrackerState::Working => "Working",
            TrackerState::Updating => "Updating",
            TrackerState::NotWorking => "Not working",
            TrackerState::Disabled => "Disabled",
            TrackerState::NotContacted => "Not contacted",
        }
    }

    fn color(self, p: &Palette) -> Hsla {
        match self {
            TrackerState::Working => p.success,
            TrackerState::Updating => p.accent_bright,
            TrackerState::NotWorking => p.danger,
            TrackerState::Disabled | TrackerState::NotContacted => p.text_dim,
        }
    }
}

fn count(n: i64) -> String {
    if n < 0 { "—".into() } else { n.to_string() }
}

impl DetailPane {
    pub(super) fn trackers_tab(&mut self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        if self.trackers_for != self.focused {
            return div()
                .p(px(16.))
                .text_color(p.text_muted)
                .child("Loading trackers…");
        }
        let now = unix_now();
        // Frame 2a: a card per tracker, then DHT and peer exchange.
        let mut list = div().flex().flex_col().gap(px(8.)).p(px(16.));
        for (i, t) in self.trackers.iter().enumerate() {
            let state = TrackerState::of(t);
            let selected = self.tracker_sel == Some(i);
            let next = if t.next_announce > now {
                format!(
                    "in {}",
                    format::eta(Some((t.next_announce - now) as u32), false)
                )
            } else {
                "—".into()
            };
            let status: SharedString = if t.failures > 0 {
                format!("{} · {} failed", state.label(), t.failures).into()
            } else {
                state.label().into()
            };
            let counts = format!(
                "tier {} · {} S / {} L · {next}",
                t.group,
                count(t.seeders),
                count(t.leechers)
            );
            list = list.child(
                card(p, selected)
                    .id(("tracker", i))
                    .debug_selector(move || format!("tracker-{i}"))
                    .when(!t.enabled, |d| d.opacity(0.6))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.tracker_sel = Some(i);
                            cx.notify();
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            this.tracker_sel = Some(i);
                            this.tracker_menu(i, ev, window, cx);
                        }),
                    )
                    .child(line(dot(state.color(p)), t.url.clone().into()))
                    .child(sub(status, state.color(p), counts, p)),
            );
        }
        let (dht, dht_color, dht_note) = match self.global.dht_nodes {
            Some(n) => ("Enabled", p.rate_up, format!("{n} nodes")),
            None => ("Off", p.text_dim, "—".to_owned()),
        };
        list = list.child(
            card(p, false)
                .child(line(dot(dht_color), "[DHT]".into()))
                .child(sub(dht.into(), dht_color, dht_note, p)),
        );
        let (pex, pex_color) = match self.global.pex {
            Some(true) => ("Enabled", p.rate_up),
            Some(false) => ("Off", p.text_dim),
            None => ("—", p.text_dim),
        };
        list = list.child(
            card(p, false)
                .child(line(dot(pex_color), "[Peer exchange]".into()))
                .child(sub(
                    pex.into(),
                    pex_color,
                    "off for private torrents".to_owned(),
                    p,
                )),
        );
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .text_size(px(12.))
            .child(
                div()
                    .id("trackers-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(list),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .px(px(16.))
                    .py(px(6.))
                    .border_t_1()
                    .border_color(p.border)
                    .child(
                        small_button("tracker-add", "Add trackers…", false, p)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(DetailEvent::AddTrackers))),
                    )
                    .child(
                        small_button("tracker-announce", "Reannounce", false, p)
                            .on_click(cx.listener(|this, _, _, _| this.send(Action::Reannounce))),
                    ),
            )
    }

    fn tracker_menu(
        &mut self,
        i: usize,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(t) = self.trackers.get(i).cloned() else {
            return;
        };
        let items = vec![
            MenuItem::new("copy", "Copy URL"),
            MenuItem::new("toggle", if t.enabled { "Disable" } else { "Enable" }),
            MenuItem::new("edit", "Edit URL…"),
            MenuItem::new("announce", "Force reannounce"),
        ];
        self.open_menu(
            items,
            ev.position,
            window,
            cx,
            move |this, id, cx| match id.as_str() {
                "copy" => this.copy(t.url.clone(), cx),
                "toggle" => {
                    this.send(Action::EnableTrackers(vec![i], !t.enabled));
                    if let Some(row) = this.trackers.get_mut(i) {
                        row.enabled = !t.enabled;
                    }
                }
                "edit" => cx.emit(DetailEvent::EditTracker {
                    index: i,
                    tier: t.group,
                    url: t.url.clone(),
                }),
                "announce" => this.send(Action::Reannounce),
                _ => {}
            },
        );
    }
}

/// A tracker card (frame 2a).
fn card(p: &Palette, selected: bool) -> gpui::Stateful<gpui::Div> {
    div()
        .id("card")
        .flex()
        .flex_col()
        .gap(px(4.))
        .px(px(12.))
        .py(px(9.))
        .rounded(px(8.))
        .border_1()
        .border_color(if selected { p.accent_bright } else { p.border })
        .bg(if selected { p.accent } else { p.background })
}

/// A card's first line: a dot and the URL or name.
fn line(lead: gpui::Div, text: SharedString) -> gpui::Div {
    div().flex().items_center().gap(px(8.)).child(lead).child(
        div()
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .text_size(px(12.))
            .child(text),
    )
}

/// A card's second line: the status in its colour, and the counts on the right.
fn sub(status: SharedString, color: Hsla, right: String, p: &Palette) -> gpui::Div {
    numerals(div())
        .flex()
        .items_center()
        .gap(px(8.))
        .pl(px(14.))
        .text_size(px(11.))
        .child(div().flex_none().text_color(color).child(status))
        .child(div().flex_1())
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_color(p.text_muted)
                .child(right),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracker_states() {
        let t = |enabled, busy, failures, successes| TrackerRow {
            enabled,
            busy,
            failures,
            successes,
            ..Default::default()
        };
        assert_eq!(
            TrackerState::of(&t(false, true, 3, 1)),
            TrackerState::Disabled
        );
        assert_eq!(
            TrackerState::of(&t(true, true, 0, 0)),
            TrackerState::Updating
        );
        assert_eq!(
            TrackerState::of(&t(true, false, 2, 5)),
            TrackerState::NotWorking
        );
        assert_eq!(
            TrackerState::of(&t(true, false, 0, 5)),
            TrackerState::Working
        );
        assert_eq!(
            TrackerState::of(&t(true, false, 0, 0)),
            TrackerState::NotContacted
        );
    }
}
