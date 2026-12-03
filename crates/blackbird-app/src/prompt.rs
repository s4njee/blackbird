//! A one-field modal prompt (rename a category, set a save path…).

use gpui::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, IntoElement,
    ParentElement, Render, SharedString, Styled, Window, actions, div, prelude::*, px,
};
use mkit::text_field::TextField;

use crate::actions::{FocusNext, FocusPrevious};
use crate::theme::palette;
use crate::ui::ButtonKind;
use crate::ui::{FocusOrder, checkbox, focus_ring};

actions!(prompt, [Submit, Cancel]);

pub const CONTEXT: &str = "Prompt";

pub fn bind(cx: &mut App) {
    cx.bind_keys([
        gpui::KeyBinding::new("enter", Submit, Some(CONTEXT)),
        gpui::KeyBinding::new("escape", Cancel, Some(CONTEXT)),
    ]);
}

pub enum PromptEvent {
    /// The text and each option's state.
    Submit(String, Vec<bool>),
    Cancel,
}

pub struct Prompt {
    title: SharedString,
    detail: SharedString,
    field: Entity<TextField>,
    /// Checkboxes under the field.
    options: Vec<(SharedString, bool)>,
    focus: FocusHandle,
    keys: FocusOrder,
}

impl EventEmitter<PromptEvent> for Prompt {}

impl Focusable for Prompt {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Prompt {
    pub fn new(
        title: impl Into<SharedString>,
        detail: impl Into<SharedString>,
        value: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let value = value.into();
        let field = cx.new(|cx| {
            let mut f = TextField::new(cx);
            f.set_value(value, cx);
            f
        });
        window.focus(&field.focus_handle(cx), cx);
        Prompt {
            title: title.into(),
            detail: detail.into(),
            field,
            options: Vec::new(),
            focus: cx.focus_handle(),
            keys: FocusOrder::default(),
        }
    }

    pub fn with_options(mut self, options: Vec<(SharedString, bool)>) -> Self {
        self.options = options;
        self
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let text = self.field.read(cx).text().trim().to_owned();
        cx.emit(PromptEvent::Submit(
            text,
            self.options.iter().map(|o| o.1).collect(),
        ));
    }
}

impl Render for Prompt {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        self.keys.begin();
        self.keys.push(self.field.focus_handle(cx));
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
        div()
            .id("prompt-backdrop")
            .key_context(CONTEXT)
            .on_action(cx.listener(|this, _: &Submit, window, cx| {
                // Enter on the focused Cancel button cancels.
                if this.keys.is_focused("cancel", window) {
                    cx.emit(PromptEvent::Cancel)
                } else {
                    this.submit(cx)
                }
            }))
            .on_action(cx.listener(|_, _: &Cancel, _, cx| cx.emit(PromptEvent::Cancel)))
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
                    .when(!self.detail.is_empty(), |d| {
                        d.child(div().text_color(p.text_muted).child(self.detail.clone()))
                    })
                    .child(self.field.clone())
                    .children(self.options.iter().enumerate().map(|(i, (label, on))| {
                        let h = self.keys.handle(format!("option-{i}"), cx);
                        focus_ring(div().id(("prompt-option", i)), &h, &p)
                            .flex()
                            .gap(px(6.))
                            .items_center()
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.options[i].1 = !this.options[i].1;
                                cx.notify();
                            }))
                            .child(checkbox(("prompt-option-box", i), *on, &p))
                            .child(label.clone())
                    }))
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
                                focus_ring(
                                    button("prompt-cancel", "Cancel", false),
                                    &self.keys.handle("cancel", cx),
                                    &p,
                                )
                                .on_click(cx.listener(|_, _, _, cx| cx.emit(PromptEvent::Cancel))),
                            )
                            .child(
                                focus_ring(
                                    button("prompt-ok", "OK", true),
                                    &self.keys.handle("ok", cx),
                                    &p,
                                )
                                .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
                            ),
                    ),
            )
    }
}
