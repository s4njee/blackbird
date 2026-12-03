//! Download/upload caps in KiB/s (plan E8.1, E8.3): the global limits popover and the
//! per-torrent "Speed limits…" dialog. Empty or 0 means unlimited.

use gpui::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, IntoElement,
    ParentElement, Render, SharedString, Styled, Window, div, prelude::*, px,
};
use mkit::text_field::{InputChanged, TextField};

use crate::actions::{FocusNext, FocusPrevious};
use crate::prompt::{CONTEXT, Cancel, Submit};
use crate::theme::palette;
use crate::ui::ButtonKind;
use crate::ui::{FocusOrder, focus_ring};

pub enum LimitsEvent {
    Apply { down_kib: u64, up_kib: u64 },
    Cancel,
}

pub struct LimitsDialog {
    title: SharedString,
    note: SharedString,
    down: Entity<TextField>,
    up: Entity<TextField>,
    error: Option<SharedString>,
    focus: FocusHandle,
    keys: FocusOrder,
    _subs: Vec<gpui::Subscription>,
}

impl EventEmitter<LimitsEvent> for LimitsDialog {}

impl Focusable for LimitsDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// "" or "0" → 0; otherwise a whole number of KiB/s.
pub fn parse_kib(text: &str) -> Result<u64, String> {
    let t = text.trim();
    if t.is_empty() {
        return Ok(0);
    }
    t.parse::<u64>()
        .map_err(|_| format!("{t:?} isn't a whole number of KiB/s"))
}

fn field_value(kib: u64) -> String {
    if kib == 0 {
        String::new()
    } else {
        kib.to_string()
    }
}

impl LimitsDialog {
    pub fn new(
        title: impl Into<SharedString>,
        note: impl Into<SharedString>,
        down_kib: u64,
        up_kib: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let make = |v: u64, cx: &mut Context<Self>| {
            cx.new(|cx| {
                let mut f = TextField::new(cx).with_placeholder("unlimited");
                f.set_value(field_value(v), cx);
                f
            })
        };
        let down = make(down_kib, cx);
        let up = make(up_kib, cx);
        window.focus(&down.focus_handle(cx), cx);
        let clear =
            |this: &mut Self, _: Entity<TextField>, _: &InputChanged, cx: &mut Context<Self>| {
                this.error = None;
                cx.notify();
            };
        let subs = vec![cx.subscribe(&down, clear), cx.subscribe(&up, clear)];
        LimitsDialog {
            title: title.into(),
            note: note.into(),
            down,
            up,
            error: None,
            focus: cx.focus_handle(),
            keys: FocusOrder::default(),
            _subs: subs,
        }
    }

    /// Which control in the Tab order has focus (tests).
    #[doc(hidden)]
    pub fn focus_debug(&self, window: &Window, cx: &App) -> Option<usize> {
        self.keys.focused_index(window, cx)
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let parsed = parse_kib(self.down.read(cx).text())
            .and_then(|d| parse_kib(self.up.read(cx).text()).map(|u| (d, u)));
        match parsed {
            Ok((down_kib, up_kib)) => cx.emit(LimitsEvent::Apply { down_kib, up_kib }),
            Err(e) => {
                self.error = Some(e.into());
                cx.notify();
            }
        }
    }
}

impl Render for LimitsDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        self.keys.begin();
        self.keys.push(self.down.focus_handle(cx));
        self.keys.push(self.up.focus_handle(cx));
        let (cancel, ok) = (self.keys.handle("cancel", cx), self.keys.handle("ok", cx));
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
        let row = |label: &'static str, field: Entity<TextField>| {
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(div().w(px(90.)).text_color(p.text_muted).child(label))
                .child(div().flex_1().child(field))
                .child(div().w(px(40.)).text_color(p.text_muted).child("KiB/s"))
        };
        div()
            .id("limits-backdrop")
            .key_context(CONTEXT)
            .on_action(cx.listener(|this, _: &Submit, window, cx| {
                if this.keys.is_focused("cancel", window) {
                    cx.emit(LimitsEvent::Cancel)
                } else {
                    this.submit(cx)
                }
            }))
            .on_action(cx.listener(|_, _: &Cancel, _, cx| cx.emit(LimitsEvent::Cancel)))
            .on_action(
                cx.listener(|this, _: &FocusNext, window, cx| this.keys.cycle(false, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &FocusPrevious, window, cx| {
                    this.keys.cycle(true, window, cx)
                }),
            )
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui::hsla(0., 0., 0., 0.45))
            .occlude()
            .child(
                div()
                    .w(px(420.))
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
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.title.clone()),
                    )
                    .child(row("Download", self.down.clone()))
                    .child(row("Upload", self.up.clone()))
                    .when(!self.note.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(px(12.))
                                .text_color(p.text_muted)
                                .child(self.note.clone()),
                        )
                    })
                    .children(
                        self.error
                            .clone()
                            .map(|e| div().text_size(px(12.)).text_color(p.danger).child(e)),
                    )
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
                            .child(
                                focus_ring(button("limits-cancel", "Cancel", false), &cancel, &p)
                                    .on_click(
                                        cx.listener(|_, _, _, cx| cx.emit(LimitsEvent::Cancel)),
                                    ),
                            )
                            .child(
                                focus_ring(button("limits-ok", "Apply", true), &ok, &p)
                                    .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
                            ),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::parse_kib;

    #[test]
    fn parses_kib() {
        assert_eq!(parse_kib(" "), Ok(0));
        assert_eq!(parse_kib("512"), Ok(512));
        assert!(parse_kib("1.5").is_err());
        assert!(parse_kib("-3").is_err());
    }
}
