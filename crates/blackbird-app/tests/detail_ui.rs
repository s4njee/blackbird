//! The detail pane through the real shell (offline: data is fed in as the engine would),
//! plan E7.

use std::sync::{Arc, RwLock};
use std::time::Instant;

use blackbird_app::shell::Shell;
use blackbird_app::state::{Tab, UiState};
use blackbird_app::theme::{AppTheme, ThemeChoice};
use blackbird_core::engine::Detail;
use blackbird_core::rows::{FileRow, PeerRow, SlimRow, StaticRow};
use blackbird_core::store::Scope;
use blackbird_core::{InfoHash, Store};
use gpui::{Entity, Focusable, Modifiers, TestAppContext, VisualTestContext};

fn hash(i: usize) -> String {
    format!("{i:040X}")
}

fn store() -> Store {
    let mut s = Store::default();
    let now = Instant::now();
    s.apply_slim(
        (0..5)
            .map(|i| SlimRow {
                hash: hash(i),
                state: 1,
                open: true,
                active: true,
                ..Default::default()
            })
            .collect(),
        Scope::All,
        now,
    );
    s.apply_static(
        (0..5)
            .map(|i| StaticRow {
                hash: hash(i),
                name: format!("torrent {i}"),
                size_bytes: 1000,
                size_chunks: 10,
                chunk_size: 100,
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
        let theme = AppTheme::resolve(ThemeChoice::Navy, true);
        mkit::core::theme::set_theme(cx, theme.mkit());
        cx.set_global(theme);
    });
    let store = Arc::new(RwLock::new(store()));
    let state = UiState {
        inspector_width: 340.0,
        ..Default::default()
    };
    let (shell, cx) =
        cx.add_window_view(|window, cx| Shell::new_offline(store.clone(), state, window, cx));
    shell.update_in(cx, |s, window, cx| {
        window.focus(&s.table.focus_handle(cx), cx)
    });
    cx.run_until_parked();
    (shell, cx)
}

fn peer(addr: &str, client: &str, down: u64) -> PeerRow {
    PeerRow {
        id: format!("{addr}:1"),
        address: addr.into(),
        port: 1,
        client: client.into(),
        down_rate: down,
        ..Default::default()
    }
}

#[gpui::test]
fn tabs_follow_the_selection_and_persist(cx: &mut TestAppContext) {
    let (shell, cx) = setup(cx);
    assert!(
        cx.debug_bounds("general-tab").is_none(),
        "nothing selected yet"
    );
    let row = cx.debug_bounds("row-0").unwrap();
    cx.simulate_click(row.center(), Modifiers::none());
    assert!(cx.debug_bounds("general-tab").is_some());

    let tab = cx.debug_bounds("tab-Peers").unwrap();
    cx.simulate_click(tab.center(), Modifiers::none());
    assert_eq!(
        shell.read_with(cx, |s, _| s.state.tab),
        Tab::Peers,
        "the open tab is saved"
    );

    // Peers arrive from the engine and sort by download rate, then by a clicked header.
    let focused: InfoHash = shell.read_with(cx, |s, cx| s.table.read(cx).focused().unwrap());
    let peers = vec![
        peer("10.0.0.1", "b", 5),
        peer("10.0.0.2", "c", 50),
        peer("10.0.0.3", "a", 1),
    ];
    shell.update(cx, |s, cx| {
        s.detail
            .update(cx, |d, cx| d.apply(Detail::Peers(focused, peers), cx))
    });
    cx.run_until_parked();
    let order = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, cx| s.detail.read(cx).debug_rows().0)
    };
    assert_eq!(
        order(&shell, cx),
        vec!["10.0.0.2:1", "10.0.0.1:1", "10.0.0.3:1"]
    );
    let client = cx.debug_bounds("peer-hdr-Client").unwrap();
    cx.simulate_click(client.center(), Modifiers::none());
    assert_eq!(
        order(&shell, cx),
        vec!["10.0.0.3:1", "10.0.0.1:1", "10.0.0.2:1"],
        "client a, b, c"
    );

    // Data for another torrent is ignored.
    shell.update(cx, |s, cx| {
        s.detail.update(cx, |d, cx| {
            d.apply(
                Detail::Peers(hash(4).parse::<InfoHash>().unwrap(), vec![]),
                cx,
            )
        })
    });
    assert_eq!(order(&shell, cx).len(), 3);
}

#[gpui::test]
fn files_tab_collapses_folders(cx: &mut TestAppContext) {
    let (shell, cx) = setup(cx);
    let row = cx.debug_bounds("row-1").unwrap();
    cx.simulate_click(row.center(), Modifiers::none());
    let tab = cx.debug_bounds("tab-Files").unwrap();
    cx.simulate_click(tab.center(), Modifiers::none());
    let focused: InfoHash = shell.read_with(cx, |s, cx| s.table.read(cx).focused().unwrap());
    let f = |path: &str| FileRow {
        path: path.into(),
        size_bytes: 10,
        size_chunks: 1,
        completed_chunks: 0,
        priority: 1,
    };
    let files = vec![f("disc1/a.flac"), f("disc1/b.flac"), f("cover.jpg")];
    shell.update(cx, |s, cx| {
        s.detail
            .update(cx, |d, cx| d.apply(Detail::Files(focused, files), cx))
    });
    cx.run_until_parked();
    let names = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, cx| s.detail.read(cx).debug_rows().1)
    };
    assert_eq!(
        names(&shell, cx),
        vec!["disc1", "a.flac", "b.flac", "cover.jpg"]
    );
    // Frame 2a's checkboxes (E24.5): unchecking skips a file, checking downloads it again,
    // and a folder's box covers its files.
    let prios = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, cx| s.detail.read(cx).debug_priorities())
    };
    let check = cx
        .debug_bounds("file-check-3")
        .expect("cover.jpg's checkbox");
    cx.simulate_click(check.center(), Modifiers::none());
    assert_eq!(prios(&shell, cx), vec![1, 1, 0], "cover.jpg skipped");
    let check = cx.debug_bounds("file-check-3").unwrap();
    cx.simulate_click(check.center(), Modifiers::none());
    assert_eq!(prios(&shell, cx), vec![1, 1, 1], "and back to normal");
    let folder = cx.debug_bounds("file-check-0").expect("disc1's checkbox");
    cx.simulate_click(folder.center(), Modifiers::none());
    assert_eq!(
        prios(&shell, cx),
        vec![0, 0, 1],
        "both files in disc1 skipped"
    );

    let toggle = cx.debug_bounds("file-toggle-0").expect("folder toggle");
    cx.simulate_click(toggle.center(), Modifiers::none());
    assert_eq!(names(&shell, cx), vec!["disc1", "cover.jpg"]);
}

#[gpui::test]
fn tab_reaches_the_detail_tabs_and_enter_opens_one(cx: &mut TestAppContext) {
    let (shell, cx) = setup(cx);
    let row = cx.debug_bounds("row-0").unwrap();
    cx.simulate_click(row.center(), Modifiers::none());
    // Table → General tab → Files tab (frame 2a's order, E24.5).
    cx.simulate_keystrokes("tab tab");
    cx.run_until_parked();
    let on_files = shell.update_in(cx, |s, window, cx| {
        s.detail.read(cx).tab_focus(1).is_focused(window)
    });
    assert!(on_files, "Tab walks from the table into the tab bar");
    // GPUI clicks a focused element when Enter is released.
    cx.simulate_keystrokes("enter");
    cx.simulate_event(gpui::KeyUpEvent {
        keystroke: gpui::Keystroke::parse("enter").unwrap(),
    });
    cx.run_until_parked();
    assert_eq!(
        shell.read_with(cx, |s, _| s.state.tab),
        Tab::Files,
        "Enter activates the focused tab"
    );
    cx.simulate_keystrokes("shift-tab shift-tab");
    cx.run_until_parked();
    let on_table = shell.update_in(cx, |s, window, cx| {
        s.table.focus_handle(cx).is_focused(window)
    });
    assert!(on_table, "Shift+Tab walks back to the table");
}
