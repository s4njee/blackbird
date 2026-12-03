//! Confirm removal (plan E6.5). Removing data always asks, shows the total size and the
//! first paths, and needs the danger button.

use blackbird_core::format;
use gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, FontWeight, IntoElement, ParentElement,
    Render, SharedString, Styled, Window, div, prelude::*, px,
};

use crate::actions::{FocusNext, FocusPrevious};
use crate::prompt::{CONTEXT, Cancel, Submit};
use crate::theme::palette;
use crate::ui::ButtonKind;
use crate::ui::{FocusOrder, checkbox, focus_ring, mono, tab_stop};

pub enum RemoveEvent {
    Confirm { with_data: bool, dont_ask: bool },
    Cancel,
}

/// What the dialog shows.
pub struct RemoveSummary {
    pub names: Vec<String>,
    pub with_data: bool,
    /// Paths that will be deleted (first few shown).
    pub paths: Vec<String>,
    /// Torrents whose data won't be deleted, and why.
    pub refused: Vec<String>,
    pub total_bytes: u64,
    /// "moved to the trash" / "permanently deleted" / "deleted on the daemon's machine".
    pub disposal: &'static str,
    /// Why data can't be deleted at all (no download roots on a remote profile…).
    pub blocked: Option<String>,
}

pub struct RemoveDialog {
    summary: RemoveSummary,
    dont_ask: bool,
    focus: FocusHandle,
    keys: FocusOrder,
}

impl EventEmitter<RemoveEvent> for RemoveDialog {}

impl Focusable for RemoveDialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl RemoveDialog {
    pub fn new(summary: RemoveSummary, cx: &mut Context<Self>) -> Self {
        RemoveDialog {
            summary,
            dont_ask: false,
            focus: cx.focus_handle(),
            keys: FocusOrder::default(),
        }
    }
}

impl Render for RemoveDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let s = &self.summary;
        let n = s.names.len();
        let what = if n == 1 {
            format!("\"{}\"", s.names[0])
        } else {
            format!("{n} torrents")
        };
        let title: SharedString = if s.with_data {
            "Remove and delete data?".into()
        } else {
            "Remove from rtorrent?".into()
        };
        let can_confirm = !(s.with_data && (s.blocked.is_some() || s.paths.is_empty()));
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(div().font_weight(FontWeight::MEDIUM).child(what));
        if s.with_data {
            if let Some(b) = &s.blocked {
                body = body.child(div().text_color(p.danger).child(b.clone()));
            } else if s.paths.is_empty() {
                body = body.child(
                    div()
                        .text_color(p.danger)
                        .child("Nothing can be deleted safely:"),
                );
            } else {
                body = body.child(div().text_color(p.text_muted).child(format!(
                    "{} in {} location{} will be {}:",
                    format::bytes(s.total_bytes),
                    s.paths.len(),
                    if s.paths.len() == 1 { "" } else { "s" },
                    s.disposal
                )));
                let mut list = mono(div())
                    .flex()
                    .flex_col()
                    .text_size(px(11.))
                    .text_color(p.text);
                for path in s.paths.iter().take(5) {
                    list = list.child(
                        div()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(path.clone()),
                    );
                }
                if s.paths.len() > 5 {
                    list = list.child(
                        div()
                            .text_color(p.text_muted)
                            .child(format!("…and {} more", s.paths.len() - 5)),
                    );
                }
                body = body.child(list);
            }
            for r in s.refused.iter().take(5) {
                body = body.child(
                    div()
                        .text_color(p.warning)
                        .text_size(px(12.))
                        .child(r.clone()),
                );
            }
        } else {
            body = body.child(
                div()
                    .text_color(p.text_muted)
                    .child("The torrents leave rtorrent; their files stay on disk."),
            );
        }
        let button = |id: &'static str, text: String, danger: bool| {
            crate::ui::dialog_button(
                id,
                text,
                if danger {
                    ButtonKind::Danger
                } else {
                    ButtonKind::Secondary
                },
                &p,
            )
        };
        let with_data = s.with_data;
        self.keys.begin();
        let dont_ask = (!with_data).then(|| self.keys.handle("dont-ask", cx));
        let cancel = self.keys.handle("cancel", cx);
        let ok = can_confirm.then(|| self.keys.handle("ok", cx));
        div()
            .id("remove-backdrop")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            // Enter confirms only from the focused confirm button; otherwise it cancels.
            .on_action(cx.listener(move |this, _: &Submit, window, cx| {
                if this.keys.is_focused("ok", window) {
                    cx.emit(RemoveEvent::Confirm { with_data, dont_ask: this.dont_ask })
                } else {
                    cx.emit(RemoveEvent::Cancel)
                }
            }))
            .on_action(cx.listener(|_, _: &Cancel, _, cx| cx.emit(RemoveEvent::Cancel)))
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
                    .w(px(520.))
                    .p(px(20.))
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .rounded(px(10.))
                    .bg(p.hover)
                    .shadow_lg()
                    .border_1()
                    .border_color(if with_data { p.danger } else { p.border })
                    .text_color(p.text)
                    .child(div().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).child(title))
                    .child(body)
                    .when(!with_data, |d| {
                        d.child(
                            tab_stop(div().id("remove-dont-ask"), dont_ask.as_ref(), &p)
                                .debug_selector(|| "remove-dont-ask".into())
                                .flex()
                                .gap(px(6.))
                                .items_center()
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.dont_ask = !this.dont_ask;
                                    cx.notify();
                                }))
                                .child(checkbox("remove-dont-ask-box", self.dont_ask, &p))
                                .child("Don't ask again when removing torrents (data deletion always asks)"),
                        )
                    })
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
                            .child(focus_ring(button("remove-cancel", "Cancel".into(), false), &cancel, &p).on_click(cx.listener(|_, _, _, cx| cx.emit(RemoveEvent::Cancel))))
                            .when(can_confirm, |d| {
                                d.child(
                                    tab_stop(button("remove-ok", if with_data { "Remove and delete data".into() } else { "Remove".into() }, true), ok.as_ref(), &p).on_click(
                                        cx.listener(move |this, _, _, cx| cx.emit(RemoveEvent::Confirm { with_data, dont_ask: this.dont_ask })),
                                    ),
                                )
                            }),
                    ),
            )
    }
}
