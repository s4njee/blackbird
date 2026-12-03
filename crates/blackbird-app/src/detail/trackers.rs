//! Trackers tab (plan E7.5): status per tracker, DHT and PeX rows, add/enable/disable/edit.

use blackbird_core::log::unix_now;
use blackbird_core::rows::TrackerRow;
use blackbird_core::{Action, format};
use gpui::{
    Context, Hsla, IntoElement, MouseButton, MouseDownEvent, ParentElement, SharedString, Styled,
    Window, div, prelude::*, px,
};
use mkit::context_menu::MenuItem;

use super::{DetailEvent, DetailPane, ROW, cell, head, small_button};
use crate::theme::Palette;
use crate::ui::{dot, mono, numerals};

const TIER_W: f32 = 44.;
const STATUS_W: f32 = 120.;
const NUM_W: f32 = 64.;
const NEXT_W: f32 = 100.;
const MSG_W: f32 = 180.;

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
                .p(px(12.))
                .text_color(p.text_muted)
                .child("Loading trackers…");
        }
        let now = unix_now();
        let header = div()
            .flex()
            .flex_none()
            .h(px(ROW))
            .items_center()
            .border_b_1()
            .border_color(p.border)
            .child(head("URL", None, false, p))
            .child(head("Tier", Some(TIER_W), true, p))
            .child(head("Status", Some(STATUS_W), false, p))
            .child(head("Seeds", Some(NUM_W), true, p))
            .child(head("Peers", Some(NUM_W), true, p))
            .child(head("Next announce", Some(NEXT_W), true, p))
            .child(head("Message", Some(MSG_W), false, p));
        let mut list = div().flex().flex_col();
        let pseudo = |name: &'static str, status: String, color: Hsla, note: &'static str| {
            div()
                .flex()
                .h(px(ROW))
                .items_center()
                .text_color(p.text_muted)
                .child(cell(name, None, false))
                .child(cell("", Some(TIER_W), true))
                .child(
                    div()
                        .w(px(STATUS_W))
                        .flex_none()
                        .px(px(6.))
                        .flex()
                        .gap(px(6.))
                        .items_center()
                        .child(dot(color))
                        .child(status),
                )
                .child(cell("", Some(NUM_W), true))
                .child(cell("", Some(NUM_W), true))
                .child(cell("", Some(NEXT_W), true))
                .child(cell(note, Some(MSG_W), false))
        };
        let (dht, dht_color) = match self.global.dht_nodes {
            Some(n) => (format!("{n} nodes"), p.success),
            None => ("Off".into(), p.text_dim),
        };
        list = list.child(pseudo("** [DHT] **", dht, dht_color, "global"));
        let (pex, pex_color) = match self.global.pex {
            Some(true) => ("On".into(), p.success),
            Some(false) => ("Off".into(), p.text_dim),
            None => ("—".into(), p.text_dim),
        };
        list = list.child(pseudo(
            "** [PeX] **",
            pex,
            pex_color,
            "global; off for private torrents",
        ));
        for (i, t) in self.trackers.iter().enumerate() {
            let state = TrackerState::of(t);
            let selected = self.tracker_sel == Some(i);
            let next = if t.next_announce > now {
                format::eta(Some((t.next_announce - now) as u32), false)
            } else {
                "—".into()
            };
            let message: SharedString = if t.failures > 0 {
                format!(
                    "{} failed announce{}",
                    t.failures,
                    if t.failures == 1 { "" } else { "s" }
                )
                .into()
            } else {
                "".into()
            };
            list = list.child(
                div()
                    .id(("tracker", i))
                    .flex()
                    .h(px(ROW))
                    .items_center()
                    .when(i % 2 == 0, |d| d.bg(p.zebra))
                    .when(!t.enabled, |d| d.text_color(p.text_dim))
                    .when(selected, |d| d.bg(p.accent).text_color(p.accent_text))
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
                    .child(mono(cell(t.url.clone(), None, false)))
                    .child(numerals(cell(t.group.to_string(), Some(TIER_W), true)))
                    .child(
                        div()
                            .w(px(STATUS_W))
                            .flex_none()
                            .px(px(6.))
                            .flex()
                            .gap(px(6.))
                            .items_center()
                            .child(dot(state.color(p)))
                            .child(state.label()),
                    )
                    .child(numerals(cell(count(t.seeders), Some(NUM_W), true)))
                    .child(numerals(cell(count(t.leechers), Some(NUM_W), true)))
                    .child(numerals(cell(next, Some(NEXT_W), true)))
                    .child(cell(message, Some(MSG_W), false).text_color(p.danger)),
            );
        }
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .text_size(px(12.))
            .child(header)
            .child(div().id("trackers-scroll").flex_1().min_h_0().overflow_y_scroll().child(list))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .px(px(8.))
                    .py(px(3.))
                    .border_t_1()
                    .border_color(p.border)
                    .child(small_button("tracker-add", "Add trackers…", false, p).on_click(cx.listener(|_, _, _, cx| cx.emit(DetailEvent::AddTrackers))))
                    .child(small_button("tracker-announce", "Reannounce", false, p).on_click(cx.listener(|this, _, _, _| this.send(Action::Reannounce))))
                    .child(div().flex_1())
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.text_muted)
                            .child("rtorrent can't edit a tracker in place: editing disables it and adds the new URL."),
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
