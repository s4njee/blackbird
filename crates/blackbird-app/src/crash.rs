//! Crash reports (plan E11.2): a panic hook writes one to `~/.local/state/blackbird/desktop/crash/`,
//! and the next launch says so.

use std::path::{Path, PathBuf};

use gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, FontWeight, IntoElement, ParentElement,
    Render, SharedString, Styled, Window, div, prelude::*, px,
};

use crate::actions::{FocusNext, FocusPrevious};
use crate::prompt::{CONTEXT, Cancel, Submit};
use crate::theme::palette;
use crate::ui::{FocusOrder, focus_ring};

/// `$XDG_STATE_HOME/blackbird/desktop/crash` (or `BLACKBIRD_CRASH_DIR`).
pub fn dir() -> PathBuf {
    if let Some(d) = std::env::var_os("BLACKBIRD_CRASH_DIR") {
        return d.into();
    }
    dirs::state_dir()
        .or_else(dirs::config_dir)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(blackbird_core::legacy::NAME)
        .join("desktop")
        .join("crash")
}

/// The report for a panic: what, where, the backtrace and the version.
pub fn report(
    info: &std::panic::PanicHookInfo<'_>,
    backtrace: &std::backtrace::Backtrace,
) -> String {
    let what = info
        .payload()
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| info.payload().downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "(non-string panic payload)".into());
    let at = info
        .location()
        .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
        .unwrap_or_default();
    let thread = std::thread::current()
        .name()
        .unwrap_or("unnamed")
        .to_owned();
    format!(
        "Blackbird {} crashed\nthread: {thread}\npanic: {what}\nat: {at}\nos: {} {}\n\n{backtrace}\n",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
    )
}

/// Write reports into `dir` on panic, then run the default hook (which prints to stderr).
pub fn install(dir: PathBuf) {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let bt = std::backtrace::Backtrace::force_capture();
        let name = format!(
            "crash-{}.txt",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0)
        );
        if std::fs::create_dir_all(&dir).is_ok() {
            let _ = std::fs::write(dir.join(name), report(info, &bt));
        }
        default(info);
    }));
}

/// Reports not shown yet (newest first).
pub fn pending(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension().is_some_and(|e| e == "txt")
                && p.file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with("crash-"))
        })
        .collect();
    out.sort();
    out.reverse();
    out
}

/// Move shown reports into `seen/` so they're only announced once.
pub fn mark_seen(dir: &Path, reports: &[PathBuf]) {
    let seen = dir.join("seen");
    if std::fs::create_dir_all(&seen).is_err() {
        return;
    }
    for r in reports {
        if let Some(name) = r.file_name() {
            let _ = std::fs::rename(r, seen.join(name));
        }
    }
}

pub enum NoticeEvent {
    Dismiss,
    ShowReport,
}

/// "Blackbird quit unexpectedly last time" (E11.2).
pub struct CrashNotice {
    summary: SharedString,
    path: PathBuf,
    focus: FocusHandle,
    keys: FocusOrder,
}

impl EventEmitter<NoticeEvent> for CrashNotice {}

impl Focusable for CrashNotice {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl CrashNotice {
    pub fn new(path: PathBuf, cx: &mut Context<Self>) -> Self {
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let summary = text
            .lines()
            .find_map(|l| l.strip_prefix("panic: "))
            .unwrap_or("unknown error")
            .to_owned();
        CrashNotice {
            summary: summary.into(),
            path,
            focus: cx.focus_handle(),
            keys: FocusOrder::default(),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Render for CrashNotice {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        self.keys.begin();
        let (show, ok) = (self.keys.handle("show", cx), self.keys.handle("ok", cx));
        let hover = p.control_hover;
        let button = |id: &'static str, text: &'static str, primary: bool| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .h(px(28.))
                .px(px(12.))
                .flex()
                .items_center()
                .rounded(px(6.))
                .font_weight(FontWeight::MEDIUM)
                .cursor_pointer()
                .when(primary, |d| {
                    d.bg(p.accent_fill).text_color(p.text_on_accent)
                })
                .when(!primary, move |d| {
                    d.border_1()
                        .border_color(p.input_border)
                        .hover(move |s| s.bg(hover))
                })
                .child(text)
        };
        div()
            .id("crash-backdrop")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Submit, window, cx| {
                cx.emit(if this.keys.is_focused("show", window) {
                    NoticeEvent::ShowReport
                } else {
                    NoticeEvent::Dismiss
                })
            }))
            .on_action(cx.listener(|_, _: &Cancel, _, cx| cx.emit(NoticeEvent::Dismiss)))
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
                    .w(px(480.))
                    .p(px(20.))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .rounded(px(8.))
                    .bg(p.surface)
                    .border_1()
                    .border_color(p.border)
                    .text_color(p.text)
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Blackbird quit unexpectedly last time"),
                    )
                    .child(
                        div()
                            .text_color(p.text_muted)
                            .child(format!("The error was: {}", self.summary)),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(p.text_muted)
                            .child(format!(
                                "A report was saved to {}. Including it in a bug report helps.",
                                self.path.display()
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.))
                            .child(
                                focus_ring(button("crash-show", "Show report", false), &show, &p)
                                    .on_click(
                                        cx.listener(|_, _, _, cx| cx.emit(NoticeEvent::ShowReport)),
                                    ),
                            )
                            .child(
                                focus_ring(button("crash-ok", "OK", true), &ok, &p).on_click(
                                    cx.listener(|_, _, _, cx| cx.emit(NoticeEvent::Dismiss)),
                                ),
                            ),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_are_written_listed_and_marked_seen() {
        let dir = tempfile::tempdir().unwrap();
        let crash = dir.path().join("crash");
        install(crash.clone());
        let r = std::thread::Builder::new()
            .name("worker".into())
            .spawn(|| panic!("boom at {}", 42))
            .unwrap()
            .join();
        assert!(r.is_err());
        let _ = std::panic::take_hook();
        let reports = pending(&crash);
        assert_eq!(reports.len(), 1);
        let text = std::fs::read_to_string(&reports[0]).unwrap();
        assert!(
            text.contains("panic: boom at 42") && text.contains("thread: worker"),
            "{text}"
        );
        mark_seen(&crash, &reports);
        assert!(pending(&crash).is_empty());
        assert!(
            crash
                .join("seen")
                .join(reports[0].file_name().unwrap())
                .exists()
        );
    }
}
