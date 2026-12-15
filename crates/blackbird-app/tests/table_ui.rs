//! The torrent table driven through GPUI's headless test platform: keyboard navigation,
//! selection, header clicks (plan E4.2–E4.4).

use std::sync::{Arc, RwLock};
use std::time::Instant;

use blackbird_app::state::SortState;
use blackbird_app::table::columns::{ColumnId, ColumnLayout};
use blackbird_app::table::view::{Phase, TorrentTable};
use blackbird_app::theme::{AppTheme, ThemeChoice};
use blackbird_core::Store;
use blackbird_core::rows::{SlimRow, StaticRow};
use blackbird_core::store::Scope;
use gpui::{
    Entity, Focusable, Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px,
};

fn store(n: usize) -> Store {
    let hash = |i: usize| format!("{i:040X}");
    let mut s = Store::default();
    let now = Instant::now();
    s.apply_slim(
        (0..n)
            .map(|i| SlimRow {
                hash: hash(i),
                state: 1,
                open: true,
                active: true,
                down_rate: (i * 97 % 1000) as u64,
                ..Default::default()
            })
            .collect(),
        Scope::All,
        now,
    );
    s.apply_static(
        (0..n)
            .map(|i| StaticRow {
                hash: hash(i),
                name: format!("torrent {i:03}"),
                size_bytes: (i as u64 + 1) * 1000,
                ..Default::default()
            })
            .collect(),
        now,
    );
    s
}

fn setup(cx: &mut TestAppContext, n: usize) -> (Entity<TorrentTable>, &mut VisualTestContext) {
    cx.update(|cx| {
        blackbird_app::actions::bind(cx);
        let theme = AppTheme::resolve(ThemeChoice::Navy, true);
        mkit::core::theme::set_theme(cx, theme.mkit());
        cx.set_global(theme);
    });
    let store = Arc::new(RwLock::new(store(n)));
    let (table, cx) = cx.add_window_view(|window, cx| {
        let mut t = TorrentTable::new(
            store.clone(),
            ColumnLayout::default(),
            SortState::default(),
            cx,
        );
        t.phase = Phase::Ready;
        t.rebuild(cx);
        window.focus(&t.focus_handle(cx), cx);
        t
    });
    cx.run_until_parked();
    (table, cx)
}

fn selected_names(table: &Entity<TorrentTable>, cx: &mut VisualTestContext) -> Vec<String> {
    table.read_with(cx, |t, _| {
        let mut v: Vec<String> = (0..t.model.len())
            .filter_map(|i| t.model.row(i))
            .filter(|r| t.model.selection.contains(&r.hash))
            .map(|r| r.name.to_string())
            .collect();
        v.sort();
        v
    })
}

#[gpui::test]
fn keyboard_navigation_and_selection(cx: &mut TestAppContext) {
    let (table, cx) = setup(cx, 40);
    cx.simulate_keystrokes("down");
    assert_eq!(selected_names(&table, cx), vec!["torrent 000"]);
    cx.simulate_keystrokes("down down shift-down shift-down");
    assert_eq!(
        selected_names(&table, cx),
        vec!["torrent 002", "torrent 003", "torrent 004"]
    );
    cx.simulate_keystrokes("end");
    assert_eq!(selected_names(&table, cx), vec!["torrent 039"]);
    cx.simulate_keystrokes("home");
    assert_eq!(selected_names(&table, cx), vec!["torrent 000"]);
    cx.simulate_keystrokes("secondary-a");
    assert_eq!(selected_names(&table, cx).len(), 40);
    cx.simulate_keystrokes("escape");
    assert!(selected_names(&table, cx).is_empty());
}

#[gpui::test]
fn clicking_headers_sorts_and_clicking_rows_selects(cx: &mut TestAppContext) {
    let (table, cx) = setup(cx, 30);
    let size = cx
        .debug_bounds("hdr-Size")
        .expect("Size header is rendered");
    cx.simulate_click(size.center(), Modifiers::none());
    let sort = table.read_with(cx, |t, _| t.model.sort());
    assert_eq!(
        sort,
        SortState {
            column: ColumnId::Size,
            descending: true
        }
    );
    // Biggest first.
    assert_eq!(
        table.read_with(cx, |t, _| t.model.row(0).unwrap().name.to_string()),
        "torrent 029"
    );
    cx.simulate_click(size.center(), Modifiers::none());
    assert!(!table.read_with(cx, |t, _| t.model.sort()).descending);

    let row = cx.debug_bounds("row-3").expect("row 3 is rendered");
    cx.simulate_click(row.center(), Modifiers::none());
    assert_eq!(selected_names(&table, cx), vec!["torrent 003"]);
    let row6 = cx.debug_bounds("row-6").unwrap();
    cx.simulate_click(row6.center(), Modifiers::shift());
    assert_eq!(selected_names(&table, cx).len(), 4);
    let row1 = cx.debug_bounds("row-1").unwrap();
    cx.simulate_click(row1.center(), Modifiers::secondary_key());
    assert_eq!(selected_names(&table, cx).len(), 5);
}

#[gpui::test]
fn pressing_a_selected_row_to_drag_does_not_deselect_it(cx: &mut TestAppContext) {
    let (table, cx) = setup(cx, 5);
    let start = cx.debug_bounds("row-0").unwrap().center();
    cx.simulate_click(start, Modifiers::none());
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    assert_eq!(selected_names(&table, cx), vec!["torrent 000"]);
    let end = point(start.x + px(24.), start.y);
    cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    assert_eq!(selected_names(&table, cx), vec!["torrent 000"]);
}

#[gpui::test]
fn hiding_a_column_removes_its_header(cx: &mut TestAppContext) {
    let (table, cx) = setup(cx, 5);
    assert!(cx.debug_bounds("hdr-Ratio").is_some());
    // v1's other columns are hidden by default (E24.4) and come back from the header menu.
    assert!(cx.debug_bounds("hdr-Tracker").is_none());
    table.update(cx, |t, cx| {
        t.layout.toggle(ColumnId::Ratio);
        t.layout.toggle(ColumnId::Tracker);
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("hdr-Ratio").is_none());
    assert!(cx.debug_bounds("hdr-Tracker").is_some());
    assert!(cx.debug_bounds("hdr-Name").is_some());
}
