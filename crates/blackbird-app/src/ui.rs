//! Small shared building blocks: icons, icon buttons, dots and status colors.

use blackbird_core::Status;
use gpui::{
    App, ClickEvent, ElementId, FontWeight, Hsla, IntoElement, ParentElement, SharedString, Styled,
    Window, div, prelude::*, px, svg,
};

use crate::assets::{MONO, SANS, icon_path};
use crate::theme::Palette;

pub fn icon(name: &str, size: f32, color: Hsla) -> gpui::Svg {
    svg()
        .path(icon_path(name))
        .size(px(size))
        .flex_none()
        .text_color(color)
}

/// A 6 px round status dot.
pub fn dot(color: Hsla) -> gpui::Div {
    div().size(px(6.)).flex_none().rounded_full().bg(color)
}

/// Text color for a status label (design: Downloading accent-bright, Seeding green…).
pub fn status_color(s: Status, p: &Palette) -> Hsla {
    match s {
        Status::Downloading | Status::Checking => p.accent_bright,
        Status::Seeding | Status::Completed => p.success,
        Status::Paused | Status::Queued => p.text_muted,
        Status::Stalled => p.warning,
        Status::Errored => p.danger,
    }
}

/// Progress bar fill for a status.
pub fn bar_color(s: Status, p: &Palette) -> Hsla {
    match s {
        Status::Downloading => p.progress,
        Status::Checking | Status::Stalled => p.warning,
        Status::Seeding | Status::Completed => p.success,
        Status::Paused | Status::Queued => p.text_dim,
        Status::Errored => p.danger,
    }
}

/// A 28 px toolbar icon button with an accessible label and a tooltip.
// One flat call per toolbar button reads better than a builder for eight fields.
#[allow(clippy::too_many_arguments)]
pub fn icon_button(
    id: impl Into<ElementId>,
    icon_name: &'static str,
    label: impl Into<SharedString>,
    tooltip: impl Into<SharedString>,
    color: Hsla,
    p: &Palette,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    let hover = p.control_hover;
    let tip: SharedString = tooltip.into();
    let label: SharedString = label.into();
    div()
        .id(id)
        .size(px(28.))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .when(enabled, |d| {
            d.cursor_pointer()
                .hover(move |s| s.bg(hover))
                .on_click(on_click)
        })
        .when(!enabled, |d| d.opacity(0.4))
        .tooltip(move |_, cx| cx.new(|_| TooltipView(tip.clone())).into())
        .child(icon(icon_name, 16., color))
        .child(div().absolute().size_0().overflow_hidden().child(label))
}

/// Make an element a Tab stop with a visible keyboard focus ring (E11.3). Enter and Space
/// then click it.
pub fn tab_stop(
    el: gpui::Stateful<gpui::Div>,
    handle: Option<&gpui::FocusHandle>,
    p: &Palette,
) -> gpui::Stateful<gpui::Div> {
    let ring = p.focus;
    match handle {
        Some(h) => el
            .track_focus(h)
            .focus_visible(move |s| s.border_2().border_color(ring)),
        None => el,
    }
}

/// A plain tooltip bubble.
pub struct TooltipView(pub SharedString);

impl Render for TooltipView {
    fn render(&mut self, _: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let p = crate::theme::palette(cx);
        div()
            .px(px(8.))
            .py(px(4.))
            .rounded(px(4.))
            .bg(p.surface)
            .border_1()
            .border_color(p.border)
            .text_color(p.text)
            .text_size(px(12.))
            .child(self.0.clone())
    }
}

/// Blackbird Mono (OpenMono), for hashes, paths, addresses and logs.
pub fn mono<E: Styled>(e: E) -> E {
    e.font_family(MONO)
}

/// Tabular figures (`tnum`), so live numbers don't shift as they change. The window roots set
/// them for everything; this restates them where a value is drawn outside those roots.
pub fn tabular() -> gpui::FontFeatures {
    gpui::FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)]))
}

/// Numbers in the sans face with tabular figures, as the design draws live values.
pub fn numerals<E: Styled>(e: E) -> E {
    e.font_family(SANS).font_features(tabular())
}

/// A medium-weight 11 px section label (sidebar headings, column headers).
pub fn label(text: impl Into<SharedString>, color: Hsla) -> gpui::Div {
    div()
        .text_size(px(11.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(color)
        .child(text.into())
}

/// A 14 px checkbox (clickable when the caller adds `on_click`).
pub fn checkbox(id: impl Into<ElementId>, checked: bool, p: &Palette) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .size(px(14.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(3.))
        .border_1()
        .border_color(if checked {
            p.accent_bright
        } else {
            p.input_border
        })
        .when(checked, |d| d.bg(p.accent_fill))
        .when(checked, |d| d.child(icon("check", 10., p.text_on_accent)))
}

/// Keyboard focus order inside a dialog (E11.3). Render records each focusable control in
/// visual order; Tab and Shift+Tab then cycle through them without leaving the dialog.
#[derive(Default)]
pub struct FocusOrder {
    order: std::cell::RefCell<Vec<gpui::FocusHandle>>,
    named: std::cell::RefCell<std::collections::HashMap<String, gpui::FocusHandle>>,
}

impl FocusOrder {
    /// Start recording this frame's order.
    pub fn begin(&self) {
        self.order.borrow_mut().clear();
    }

    /// The handle for control `key` (created on first use), recorded as next in order.
    pub fn handle(&self, key: impl Into<String>, cx: &mut App) -> gpui::FocusHandle {
        let h = self
            .named
            .borrow_mut()
            .entry(key.into())
            .or_insert_with(|| cx.focus_handle())
            .clone();
        self.order.borrow_mut().push(h.clone());
        h
    }

    /// Record a control that owns its handle (a text field).
    pub fn push(&self, h: gpui::FocusHandle) {
        self.order.borrow_mut().push(h);
    }

    /// Whether control `key` has focus.
    pub fn is_focused(&self, key: &str, window: &Window) -> bool {
        self.named
            .borrow()
            .get(key)
            .is_some_and(|h| h.is_focused(window))
    }

    /// Focus control `key`.
    pub fn focus(&self, key: &str, window: &mut Window, cx: &mut App) {
        if let Some(h) = self.named.borrow().get(key).cloned() {
            window.focus(&h, cx);
        }
    }

    /// The position of the focused control in the order (tests).
    #[doc(hidden)]
    pub fn focused_index(&self, window: &Window, cx: &App) -> Option<usize> {
        self.order
            .borrow()
            .iter()
            .position(|h| h.contains_focused(window, cx))
    }

    /// Move to the next (or previous) control, wrapping around.
    pub fn cycle(&self, back: bool, window: &mut Window, cx: &mut App) {
        let order = self.order.borrow().clone();
        if order.is_empty() {
            return;
        }
        let n = order.len();
        let at = order.iter().position(|h| h.contains_focused(window, cx));
        let next = match (at, back) {
            (None, false) => 0,
            (None, true) => n - 1,
            (Some(i), false) => (i + 1) % n,
            (Some(i), true) => (i + n - 1) % n,
        };
        window.focus(&order[next], cx);
    }
}

/// Track `h` on `el` with the keyboard focus ring.
pub fn focus_ring(
    el: gpui::Stateful<gpui::Div>,
    h: &gpui::FocusHandle,
    p: &Palette,
) -> gpui::Stateful<gpui::Div> {
    tab_stop(el, Some(h), p)
}

/// A dialog button's role (E24.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    /// The action the dialog is for: filled with the accent.
    Primary,
    Secondary,
    /// A destructive action (removing with data).
    Danger,
}

/// A 28 px dialog button in the Console style (frame 2c's sheet): filled, radius 6.
pub fn dialog_button(
    id: &'static str,
    text: impl Into<SharedString>,
    kind: ButtonKind,
    p: &crate::theme::Palette,
) -> gpui::Stateful<gpui::Div> {
    let lighter = crate::theme::mix(p.control_hover, p.text, 0.08);
    div()
        .id(id)
        .debug_selector(move || id.into())
        .h(px(28.))
        .px(px(12.))
        .flex()
        .flex_none()
        .items_center()
        .rounded(px(6.))
        .text_size(px(12.))
        .font_weight(gpui::FontWeight::MEDIUM)
        .cursor_pointer()
        .map(|d| match kind {
            ButtonKind::Primary => d
                .bg(p.accent_fill)
                .text_color(p.text_on_accent)
                .hover(|s| s.opacity(0.9)),
            ButtonKind::Secondary => d
                .bg(p.control_hover)
                .text_color(p.text)
                .hover(move |s| s.bg(lighter)),
            ButtonKind::Danger => d
                .bg(p.danger)
                .text_color(p.background)
                .hover(|s| s.opacity(0.9)),
        })
        .child(text.into())
}

/// A label's colour: the design's named labels, else a stable pick by name, the same as the
/// web console's `labelTone`, so a label looks alike in both clients.
pub fn label_color(label: &str, p: &crate::theme::Palette) -> Hsla {
    // The web's tones, in its palette order: accent, up, warn, apps, error, neutral.
    let tones = [
        p.accent_bright,
        p.rate_up,
        p.warning,
        p.label_apps,
        p.danger,
        p.text_dim,
    ];
    if label.is_empty() {
        return p.text_dim;
    }
    let known = match label.to_lowercase().as_str() {
        "iso" => Some(0),
        "kernel" => Some(1),
        "archive" => Some(2),
        "apps" => Some(3),
        "media" => Some(4),
        _ => None,
    };
    let i = known.unwrap_or_else(|| {
        // `(hash * 31 + charCode) | 0` over UTF-16 code units, as in JavaScript.
        let hash = label
            .encode_utf16()
            .fold(0i32, |h, u| h.wrapping_mul(31).wrapping_add(i32::from(u)));
        (i64::from(hash).unsigned_abs() % tones.len() as u64) as usize
    });
    tones[i]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The web console's labelTone picks the same tones (web/ui/src/lib/table/format.ts).
    #[test]
    fn label_colors_match_the_web() {
        let p = crate::theme::AppTheme::resolve(crate::theme::ThemeChoice::Console, true).palette;
        assert_eq!(label_color("ISO", &p), p.accent_bright);
        assert_eq!(label_color("media", &p), p.danger);
        assert_eq!(label_color("", &p), p.text_dim);
        // JavaScript's Math.abs(hash) % 6: "Linux ISOs" 0 (accent), "Archives" 1 (up),
        // "Software" 3 (apps).
        assert_eq!(label_color("Linux ISOs", &p), p.accent_bright);
        assert_eq!(label_color("Archives", &p), p.rate_up);
        assert_eq!(label_color("Software", &p), p.label_apps);
    }
}
