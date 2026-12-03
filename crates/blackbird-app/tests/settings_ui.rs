//! The Settings window through the real shell (plan E9.1).

use std::sync::{Arc, RwLock};

use blackbird_app::shell::Shell;
use blackbird_app::state::UiState;
use blackbird_app::theme::{AppTheme, ThemeChoice};
use blackbird_core::Store;
use gpui::{Entity, Focusable, Modifiers, TestAppContext, VisualTestContext};

fn setup(cx: &mut TestAppContext) -> (Entity<Shell>, &mut VisualTestContext) {
    cx.update(|cx| {
        blackbird_app::actions::bind(cx);
        blackbird_app::prompt::bind(cx);
        cx.bind_keys(mkit::text_field::default_key_bindings());
        let theme = AppTheme::resolve(ThemeChoice::Navy, true);
        mkit::core::theme::set_theme(cx, theme.mkit());
        cx.set_global(theme);
    });
    let store = Arc::new(RwLock::new(Store::default()));
    let (shell, cx) = cx.add_window_view(|window, cx| {
        Shell::new_offline(store.clone(), UiState::default(), window, cx)
    });
    shell.update_in(cx, |s, window, cx| {
        window.focus(&s.table.focus_handle(cx), cx)
    });
    cx.run_until_parked();
    (shell, cx)
}

#[gpui::test]
fn settings_toggle_preferences_and_close(cx: &mut TestAppContext) {
    let (shell, cx) = setup(cx);
    cx.simulate_keystrokes("secondary-,");
    cx.run_until_parked();
    assert!(
        shell.read_with(cx, |s, _| s.settings.is_some()),
        "Ctrl+, (Cmd+, on macOS) opens Settings"
    );

    let downloads = cx.debug_bounds("set-nav-Downloads").expect("nav entry");
    cx.simulate_click(downloads.center(), Modifiers::none());
    assert!(shell.read_with(cx, |s, _| s.state.start_on_add));
    let start = cx.debug_bounds("set-start").expect("start-on-add option");
    cx.simulate_click(start.center(), Modifiers::none());
    assert!(
        !shell.read_with(cx, |s, _| s.state.start_on_add),
        "the shell's state follows"
    );

    let appearance = cx.debug_bounds("set-nav-Appearance").unwrap();
    cx.simulate_click(appearance.center(), Modifiers::none());
    let faceted = cx.debug_bounds("set-faceted").unwrap();
    cx.simulate_click(faceted.center(), Modifiers::none());
    assert!(
        !shell.read_with(cx, |s, cx| s.table.read(cx).model.faceted),
        "applies to the table at once"
    );

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(
        shell.read_with(cx, |s, _| s.settings.is_none()),
        "Escape closes it"
    );
}

#[gpui::test]
fn first_load_shows_skeleton_rows(cx: &mut TestAppContext) {
    let (shell, cx) = setup(cx);
    assert!(
        cx.debug_bounds("table-skeleton").is_none(),
        "an empty, loaded table shows the empty state"
    );
    shell.update(cx, |s, cx| {
        s.table.update(cx, |t, cx| {
            t.phase = blackbird_app::table::view::Phase::Loading;
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("table-skeleton").is_some());
}
