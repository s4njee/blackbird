//! The tray popover (plan E25.5, frame 2b): clicking the tray icon opens a small window by
//! it with the server's status, the rates and their last minutes, the four busiest torrents,
//! the alternative-limits switch, Pause all and Open. The shell owns the window and pushes
//! fresh [`PopoverData`] into it.
//!
//! Placing a window by the tray is up to the platform: on Wayland it is a layer-shell
//! surface anchored to the screen corner nearest the click (KDE and wlroots compositors;
//! GNOME has no layer shell, and keeps the tray menu); on X11 it is an override-redirect
//! popup at the click.

use gpui::prelude::*;
use gpui::{
    Bounds, Context, EventEmitter, FocusHandle, Focusable, FontWeight, Hsla, KeyDownEvent, Pixels,
    Window, canvas, div, fill, point, px, size,
};

use crate::theme::{Palette, palette};
use crate::ui::{dot, icon, numerals};

/// The popover's size.
pub const WIDTH: f32 = 340.;
pub const HEIGHT: f32 = 480.;

/// One busy torrent.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ActiveRow {
    pub name: String,
    pub progress: f32,
    /// "4m 12s left", or the upload rate while seeding.
    pub detail: String,
    pub down: u64,
}

/// What the popover shows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PopoverData {
    pub server: String,
    pub connected: bool,
    pub down: u64,
    pub up: u64,
    /// The last minutes of global rates, oldest first.
    pub samples: Vec<(u32, u32)>,
    pub active: Vec<ActiveRow>,
    pub alt: bool,
}

pub enum PopoverEvent {
    ToggleAlt,
    PauseAll,
    Open,
    Close,
}

pub struct TrayPopover {
    pub data: PopoverData,
    focus: FocusHandle,
    _activation: Option<gpui::Subscription>,
}

impl EventEmitter<PopoverEvent> for TrayPopover {}

impl Focusable for TrayPopover {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TrayPopover {
    pub fn new(data: PopoverData, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        // Clicking anywhere else closes it, like a menu.
        let activation = cx.observe_window_activation(window, |_, window, cx| {
            if !window.is_window_active() {
                cx.emit(PopoverEvent::Close);
            }
        });
        TrayPopover {
            data,
            focus,
            _activation: Some(activation),
        }
    }

    pub fn set(&mut self, data: PopoverData, cx: &mut Context<Self>) {
        if self.data != data {
            self.data = data;
            cx.notify();
        }
    }
}

/// Where the popover goes for a click at `(x, y)` on a `w`×`h` screen: which corner it hangs
/// from, and its margins from that corner's edges (top, right, bottom, left). A click at
/// (0, 0) means the tray didn't say: the bottom-right corner.
pub fn placement(x: i32, y: i32, w: f32, h: f32) -> (bool, bool, [f32; 4]) {
    const GAP: f32 = 8.;
    if x <= 0 && y <= 0 {
        return (false, true, [0., GAP, GAP, 0.]);
    }
    let (x, y) = (x as f32, y as f32);
    let bottom = y > h / 2.;
    let right = x > w / 2.;
    let vertical = if bottom {
        (h - y + GAP).clamp(GAP, h - HEIGHT)
    } else {
        (y + GAP).clamp(GAP, h - HEIGHT)
    };
    let horizontal = if right {
        (w - x - WIDTH / 2.).clamp(GAP, w - WIDTH)
    } else {
        (x - WIDTH / 2.).clamp(GAP, w - WIDTH)
    };
    let mut m = [0.; 4];
    m[if bottom { 2 } else { 0 }] = vertical;
    m[if right { 1 } else { 3 }] = horizontal;
    (!bottom, right, m)
}

impl Render for TrayPopover {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let d = &self.data;
        let peak = d
            .samples
            .iter()
            .map(|(a, b)| (*a).max(*b))
            .max()
            .unwrap_or(0);
        let mut active = div().flex().flex_col().gap(px(8.)).overflow_hidden();
        if d.active.is_empty() {
            active = active.child(div().text_color(p.text_muted).child(if d.connected {
                "Nothing active"
            } else {
                "—"
            }));
        }
        for r in d.active.iter().take(4) {
            active = active.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(r.name.clone()),
                    )
                    .child(
                        div().h(px(4.)).rounded(px(2.)).bg(p.track).child(
                            div()
                                .h_full()
                                .rounded(px(2.))
                                .w(gpui::relative(r.progress.clamp(0., 1.)))
                                .bg(if r.progress >= 1. {
                                    p.seeded
                                } else {
                                    p.progress
                                }),
                        ),
                    )
                    .child(
                        numerals(div())
                            .flex()
                            .justify_between()
                            .text_size(px(11.))
                            .text_color(p.text_muted)
                            .child(blackbird_core::format::percent(r.progress))
                            .child(r.detail.clone()),
                    ),
            );
        }
        let hover = p.control_hover;
        let button = |id: &'static str, text: &'static str| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .flex_1()
                .h(px(28.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .bg(p.control_hover)
                .cursor_pointer()
                .hover(move |s| s.opacity(0.9))
                .child(text)
        };
        div()
            .id("tray-popover")
            .debug_selector(|| "tray-popover".into())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|_, ev: &KeyDownEvent, _, cx| {
                if ev.keystroke.key == "escape" {
                    cx.emit(PopoverEvent::Close);
                }
            }))
            .size_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(16.))
            .rounded(px(12.))
            .border_1()
            .border_color(p.border)
            .bg(p.hover)
            .text_color(p.text)
            .text_size(px(12.))
            .font_family(crate::assets::SANS)
            .font_features(crate::ui::tabular())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(dot(if d.connected { p.success } else { p.text_dim }))
                    .child(
                        div()
                            .flex_1()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(d.server.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.text_muted)
                            .child(if d.connected { "Connected" } else { "Offline" }),
                    ),
            )
            .child(
                numerals(div())
                    .flex()
                    .gap(px(16.))
                    .text_size(px(15.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .child(icon("triangle-down", 11., p.accent_bright))
                            .child(blackbird_core::format::rate(d.down)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .child(icon("triangle-up", 11., p.rate_up))
                            .child(blackbird_core::format::rate(d.up)),
                    ),
            )
            .child(sparkline(d.samples.clone(), peak, &p))
            .child(
                div()
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.text_muted)
                    .child("Active"),
            )
            .child(active.flex_1().min_h_0())
            .child(
                div()
                    .id("popover-alt")
                    .debug_selector(|| "popover-alt".into())
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .cursor_pointer()
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(PopoverEvent::ToggleAlt)))
                    .child(switch(d.alt, &p))
                    .child(icon(
                        "turtle",
                        13.,
                        if d.alt { p.accent_bright } else { p.text_muted },
                    ))
                    .child("Alternative speed limits"),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        button("popover-pause", "Pause all")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(PopoverEvent::PauseAll))),
                    )
                    .child(
                        button("popover-open", "Open Blackbird")
                            .bg(p.accent_fill)
                            .text_color(p.text_on_accent)
                            .hover(move |s| s.bg(hover))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(PopoverEvent::Open))),
                    ),
            )
    }
}

/// A small on/off switch.
fn switch(on: bool, p: &Palette) -> impl IntoElement {
    div()
        .w(px(28.))
        .h(px(16.))
        .flex_none()
        .rounded(px(8.))
        .p(px(2.))
        .flex()
        .when(on, |d| d.justify_end())
        .bg(if on { p.accent_fill } else { p.track })
        .child(div().size(px(12.)).rounded_full().bg(p.text))
}

/// The last minutes of the global rates as two lines (down in the accent, up in cyan).
fn sparkline(samples: Vec<(u32, u32)>, peak: u32, p: &Palette) -> impl IntoElement {
    let (down, up, base): (Hsla, Hsla, Hsla) = (p.accent_bright, p.rate_up, p.divider);
    div().h(px(44.)).w_full().child(
        canvas(
            move |_, _, _| samples,
            move |b: Bounds<Pixels>, samples, window, _| {
                let (x0, y0) = (f32::from(b.origin.x), f32::from(b.origin.y));
                let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
                window.paint_quad(fill(
                    Bounds::new(point(px(x0), px(y0 + h - 1.)), size(px(w), px(1.))),
                    base,
                ));
                if samples.len() < 2 || peak == 0 {
                    return;
                }
                let top = peak as f32 * 1.1;
                let step = w / (samples.len() - 1) as f32;
                for (series, color) in [(0usize, down), (1, up)] {
                    let mut line = gpui::PathBuilder::stroke(px(1.5));
                    for (k, s) in samples.iter().enumerate() {
                        let v = if series == 0 { s.0 } else { s.1 };
                        let at = point(
                            px(x0 + k as f32 * step),
                            px(y0 + h - 1. - (v as f32 / top) * (h - 2.)),
                        );
                        if k == 0 {
                            line.move_to(at)
                        } else {
                            line.line_to(at)
                        }
                    }
                    if let Ok(path) = line.build() {
                        window.paint_path(path, color);
                    }
                }
            },
        )
        .size_full(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hangs_from_the_corner_nearest_the_click() {
        // A bottom-right tray on a 1920×1080 screen: bottom and right, above the panel.
        let (top, right, m) = placement(1850, 1060, 1920., 1080.);
        assert!(!top && right);
        assert_eq!(m[2], 28.);
        assert_eq!(m[1], 8., "clamped to the screen edge");
        // A top-left panel.
        let (top, right, m) = placement(300, 12, 1920., 1080.);
        assert!(top && !right);
        assert_eq!((m[0], m[3]), (20., 130.));
        // No position: the bottom-right corner.
        assert_eq!(
            placement(0, 0, 1920., 1080.),
            (false, true, [0., 8., 8., 0.])
        );
    }
}
