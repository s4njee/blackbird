//! Keyboard use inside dialogs (plan E11.3): Tab cycles through a dialog's own controls,
//! and Enter on a focused Cancel button cancels.

use std::cell::RefCell;
use std::rc::Rc;

use blackbird_app::limits_dialog::{LimitsDialog, LimitsEvent};
use blackbird_app::theme::{AppTheme, ThemeChoice};
use gpui::{Focusable, TestAppContext};

#[gpui::test]
fn tab_cycles_and_enter_respects_the_focused_button(cx: &mut TestAppContext) {
    cx.update(|cx| {
        blackbird_app::actions::bind(cx);
        blackbird_app::prompt::bind(cx);
        cx.bind_keys(mkit::text_field::default_key_bindings());
        let theme = AppTheme::resolve(ThemeChoice::Navy, true);
        mkit::core::theme::set_theme(cx, theme.mkit());
        cx.set_global(theme);
    });
    // `tab` is bound in the main window's context; give the dialog that context too.
    let (dialog, cx) =
        cx.add_window_view(|window, cx| LimitsDialog::new("Limits", "", 100, 0, window, cx));
    let events: Rc<RefCell<Vec<&'static str>>> = Rc::default();
    let sink = events.clone();
    cx.update(|_, cx| {
        cx.subscribe(&dialog, move |_, ev: &LimitsEvent, _| {
            sink.borrow_mut().push(match ev {
                LimitsEvent::Apply { .. } => "apply",
                LimitsEvent::Cancel => "cancel",
            })
        })
        .detach()
    });
    cx.run_until_parked();
    let focused = |cx: &mut gpui::VisualTestContext| {
        dialog.update_in(cx, |d, window, cx| d.focus_debug(window, cx))
    };
    assert_eq!(focused(cx), Some(0), "the download field starts focused");
    cx.dispatch_action(blackbird_app::actions::FocusNext);
    assert_eq!(focused(cx), Some(1), "upload field");
    cx.dispatch_action(blackbird_app::actions::FocusNext);
    assert_eq!(focused(cx), Some(2), "Cancel");
    cx.dispatch_action(blackbird_app::actions::FocusNext);
    cx.dispatch_action(blackbird_app::actions::FocusNext);
    assert_eq!(focused(cx), Some(0), "wraps around");
    cx.dispatch_action(blackbird_app::actions::FocusPrevious);
    cx.dispatch_action(blackbird_app::actions::FocusPrevious);
    assert_eq!(focused(cx), Some(2), "Shift+Tab goes back to Cancel");
    cx.dispatch_action(blackbird_app::prompt::Submit);
    assert_eq!(*events.borrow(), vec!["cancel"], "Enter on Cancel cancels");
    let _ = dialog.read_with(cx, |d, cx| d.focus_handle(cx));
}
