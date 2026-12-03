//! Sidebar filters and search through the real shell (offline: no daemon), plan E5.

use std::sync::{Arc, RwLock};
use std::time::Instant;

use blackbird_app::shell::Shell;
use blackbird_app::state::UiState;
use blackbird_app::table::filter::StatusFilter;
use blackbird_app::theme::{AppTheme, ThemeChoice};
use blackbird_core::Store;
use blackbird_core::rows::{SlimRow, StaticRow};
use blackbird_core::store::Scope;
use gpui::{Entity, Focusable, Modifiers, TestAppContext, VisualTestContext};

fn store() -> Store {
    let hash = |i: usize| format!("{i:040X}");
    let mut s = Store::default();
    let now = Instant::now();
    s.apply_slim(
        (0..60)
            .map(|i| SlimRow {
                hash: hash(i),
                state: 1,
                open: true,
                active: i % 2 == 0,
                complete: i % 4 == 0,
                completed_bytes: 50,
                ..Default::default()
            })
            .collect(),
        Scope::All,
        now,
    );
    s.apply_static(
        (0..60)
            .map(|i| StaticRow {
                hash: hash(i),
                name: format!("{} {i}", if i % 3 == 0 { "ubuntu" } else { "debian" }),
                size_bytes: 100,
                category: if i % 5 == 0 {
                    "Linux ISOs".into()
                } else {
                    "Media".into()
                },
                tracker_urls: format!("https://tr{}.example.org/a|", i % 3),
                ..Default::default()
            })
            .collect(),
        now,
    );
    s
}

fn setup(cx: &mut TestAppContext) -> (Entity<Shell>, &mut VisualTestContext) {
    cx.update(|cx| {
        blackbird_app::actions::bind(cx);
        cx.bind_keys(mkit::text_field::default_key_bindings());
        let theme = AppTheme::resolve(ThemeChoice::Navy, true);
        mkit::core::theme::set_theme(cx, theme.mkit());
        cx.set_global(theme);
    });
    let store = Arc::new(RwLock::new(store()));
    let state = UiState {
        sidebar_width: 220.0,
        ..Default::default()
    };
    let (shell, cx) =
        cx.add_window_view(|window, cx| Shell::new_offline(store.clone(), state, window, cx));
    // As at launch: the table has focus.
    shell.update_in(cx, |s, window, cx| {
        window.focus(&s.table.focus_handle(cx), cx)
    });
    cx.run_until_parked();
    (shell, cx)
}

fn shown(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> usize {
    shell.read_with(cx, |s, cx| s.table.read(cx).model.len())
}

#[gpui::test]
fn sidebar_entries_filter_and_toggle(cx: &mut TestAppContext) {
    let (shell, cx) = setup(cx);
    assert_eq!(shown(&shell, cx), 60);
    let seeding = cx.debug_bounds("st-Seeding").expect("Seeding entry");
    cx.simulate_click(seeding.center(), Modifiers::none());
    assert_eq!(
        shell.read_with(cx, |s, _| s.state.filter.status),
        Some(StatusFilter::Seeding)
    );
    assert_eq!(shown(&shell, cx), 15);
    // Combine with a category (AND).
    let cat = cx.debug_bounds("cat-Linux ISOs").expect("category entry");
    cx.simulate_click(cat.center(), Modifiers::none());
    assert_eq!(shown(&shell, cx), 3, "i%4==0 and i%5==0 → 0, 20, 40");
    // Clicking a selected entry deselects it; "All" clears the status.
    cx.simulate_click(cat.center(), Modifiers::none());
    assert_eq!(shown(&shell, cx), 15);
    let all = cx.debug_bounds("st-all").unwrap();
    cx.simulate_click(all.center(), Modifiers::none());
    assert_eq!(shown(&shell, cx), 60);
    // Trackers group by registrable domain, in a section that starts collapsed (E24.2).
    assert!(cx.debug_bounds("tr-example.org").is_none());
    let toggle = cx.debug_bounds("tr-toggle").expect("Trackers heading");
    cx.simulate_click(toggle.center(), Modifiers::none());
    let tr = cx.debug_bounds("tr-example.org").expect("tracker group");
    cx.simulate_click(tr.center(), Modifiers::none());
    assert_eq!(shown(&shell, cx), 60);
}

#[gpui::test]
fn typing_filters_and_escape_clears(cx: &mut TestAppContext) {
    let (shell, cx) = setup(cx);
    cx.simulate_keystrokes("secondary-f");
    cx.simulate_input("ubuntu");
    cx.run_until_parked();
    assert_eq!(shell.read_with(cx, |s, cx| s.search_text(cx)), "ubuntu");
    assert_eq!(
        shell.read_with(cx, |s, _| s.state.filter.query.clone()),
        "ubuntu"
    );
    assert_eq!(shown(&shell, cx), 20);
    cx.simulate_input(" cat:linux");
    cx.run_until_parked();
    assert_eq!(shown(&shell, cx), 4, "i%3==0 and i%5==0 → 0, 15, 30, 45");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(shown(&shell, cx), 60);
    assert!(shell.read_with(cx, |s, _| s.state.filter.is_empty()));
    let table_focused = shell.update_in(cx, |s, window, cx| {
        s.table.focus_handle(cx).is_focused(window)
    });
    assert!(table_focused, "Escape returns focus to the table");
}
