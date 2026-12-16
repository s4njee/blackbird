//! The Settings window through the real shell (plan E9.1).

use std::sync::{Arc, RwLock};

use blackbird_app::shell::Shell;
use blackbird_app::state::UiState;
use blackbird_app::theme::{AppTheme, ThemeChoice};
use blackbird_core::Store;
use gpui::{
    Bounds, Entity, Focusable, Modifiers, Pixels, ScrollDelta, ScrollWheelEvent, TestAppContext,
    VisualTestContext, point, px,
};

/// `selector`'s bounds once the Settings body has scrolled it into view.
fn reveal(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    for _ in 0..40 {
        let body = cx.debug_bounds("settings-body").expect("settings body");
        let b = cx.debug_bounds(selector).expect(selector);
        if b.center().y < body.bottom() - px(4.) && b.center().y > body.top() + px(4.) {
            return b;
        }
        let down = b.center().y > body.center().y;
        cx.simulate_event(ScrollWheelEvent {
            position: body.center(),
            delta: ScrollDelta::Pixels(point(px(0.), if down { px(-60.) } else { px(60.) })),
            ..Default::default()
        });
        cx.run_until_parked();
    }
    panic!("{selector} never scrolled into view")
}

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

    // Frame 2d's tabs (E25.4): v1's Downloads lives in Transfers.
    for tab in [
        "set-nav-General",
        "set-nav-Transfers",
        "set-nav-Schedule",
        "set-nav-Network",
        "set-nav-Servers",
        "set-nav-Notifications",
        "set-nav-Advanced",
        "set-nav-System Log",
        "set-nav-Diagnostics",
        "set-nav-Activity",
        "set-nav-RSS",
    ] {
        assert!(cx.debug_bounds(tab).is_some(), "{tab}");
    }
    let transfers = cx.debug_bounds("set-nav-Transfers").expect("tab");
    cx.simulate_click(transfers.center(), Modifiers::none());
    assert!(shell.read_with(cx, |s, _| s.state.start_on_add));
    let start = cx.debug_bounds("set-start").expect("start-on-add option");
    cx.simulate_click(start.center(), Modifiers::none());
    assert!(
        !shell.read_with(cx, |s, _| s.state.start_on_add),
        "the shell's state follows"
    );

    // New in Transfers: trash .torrent files after adding.
    let trash = cx.debug_bounds("set-trash-torrent").expect("trash option");
    cx.simulate_click(trash.center(), Modifiers::none());
    assert!(shell.read_with(cx, |s, _| s.state.trash_torrent_files));

    let general = cx.debug_bounds("set-nav-General").unwrap();
    cx.simulate_click(general.center(), Modifiers::none());
    let close_tray = cx.debug_bounds("set-close-tray").expect("tray option");
    cx.simulate_click(close_tray.center(), Modifiers::none());
    assert!(shell.read_with(cx, |s, _| s.state.close_to_tray));
    let faceted = reveal(cx, "set-faceted");
    cx.simulate_click(faceted.center(), Modifiers::none());
    assert!(
        !shell.read_with(cx, |s, cx| s.table.read(cx).model.faceted),
        "applies to the table at once"
    );

    let notifications = cx.debug_bounds("set-nav-Notifications").unwrap();
    cx.simulate_click(notifications.center(), Modifiers::none());
    let disk = cx
        .debug_bounds("set-notify-disk")
        .expect("disk warnings preference");
    cx.simulate_click(disk.center(), Modifiers::none());
    assert!(!shell.read_with(cx, |s, _| s.state.notify_disk));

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

/// The Connect sheet (E25.3): each transport's fields build its URL, and the toggles and
/// path mappings land in the profile.
#[gpui::test]
fn connect_sheet_builds_profiles(cx: &mut TestAppContext) {
    use blackbird_app::connect_dialog::{ConnectDialog, Transport, connected_line};
    use blackbird_core::profile::PathMap;
    cx.update(|cx| {
        blackbird_app::actions::bind(cx);
        blackbird_app::prompt::bind(cx);
        cx.bind_keys(mkit::text_field::default_key_bindings());
        let theme = AppTheme::resolve(ThemeChoice::Navy, true);
        mkit::core::theme::set_theme(cx, theme.mkit());
        cx.set_global(theme);
    });
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.toml");
    let (sheet, cx) =
        cx.add_window_view(|window, cx| ConnectDialog::new(None, config.clone(), window, cx));
    cx.run_until_parked();
    let profile = |cx: &mut VisualTestContext| sheet.read_with(cx, |d, cx| d.profile(cx));

    // SCGI over SSH, picked on the segmented control.
    let ssh = cx.debug_bounds("t-ssh").expect("transport control");
    cx.simulate_click(ssh.center(), Modifiers::none());
    sheet.update(cx, |d, cx| {
        d.fill("name", "box", cx);
        d.fill("ssh-host", "me@box", cx);
        d.fill("ssh-port", "2222", cx);
        d.fill("ssh-socket", "/home/me/rpc.socket", cx);
    });
    let p = profile(cx);
    assert_eq!(p.name, "box");
    assert_eq!(p.url, "ssh://me@box:2222/home/me/rpc.socket");
    assert!(!p.local_filesystem && !p.connect_at_launch && p.path_map.is_empty());
    assert!(p.endpoint().is_ok());

    // Connect at launch and a path mapping.
    for id in ["launch", "map"] {
        let b = cx.debug_bounds(id).unwrap();
        cx.simulate_click(b.center(), Modifiers::none());
    }
    let add = cx.debug_bounds("add-map").expect("Add mapping");
    cx.simulate_click(add.center(), Modifiers::none());
    sheet.update(cx, |d, cx| {
        d.fill("map-remote-0", "/mnt/data", cx);
        d.fill("map-local-0", "/Volumes/data", cx);
    });
    let p = profile(cx);
    assert!(p.connect_at_launch);
    assert_eq!(
        p.path_map,
        vec![PathMap {
            remote: "/mnt/data".into(),
            local: "/Volumes/data".into()
        }]
    );

    // The port is left out when it is SSH's own; other transports build their URLs.
    sheet.update(cx, |d, cx| d.fill("ssh-port", "22", cx));
    assert_eq!(profile(cx).url, "ssh://me@box/home/me/rpc.socket");
    sheet.update(cx, |d, cx| {
        d.set_transport(Transport::Tcp, cx);
        d.fill("tcp-host", "seedbox", cx);
        d.fill("tcp-port", "5000", cx);
    });
    assert_eq!(profile(cx).url, "scgi://seedbox:5000");
    sheet.update(cx, |d, cx| {
        d.set_transport(Transport::Http, cx);
        d.fill("http-url", "https://seedbox/RPC2", cx);
        d.fill("user", "me", cx);
    });
    let p = profile(cx);
    assert_eq!(
        (p.url.as_str(), p.user.as_deref()),
        ("https://seedbox/RPC2", Some("me"))
    );
    sheet.update(cx, |d, cx| {
        d.set_transport(Transport::Unix, cx);
        d.fill("socket", "/run/rtorrent/rpc.socket", cx);
    });
    let p = profile(cx);
    assert_eq!(p.url, "unix:///run/rtorrent/rpc.socket");
    assert!(
        p.local_filesystem && p.user.is_none(),
        "a user is for HTTP only"
    );

    let line = connected_line(
        Transport::Ssh,
        &blackbird_core::ConnectionReport {
            client_version: "0.15.7".into(),
            library_version: "0.15.7".into(),
            protocol: rtorrent_rpc::Protocol::Json,
            latency: std::time::Duration::from_millis(18),
            torrents: 412,
            warning: None,
        },
    );
    assert_eq!(
        line,
        "✓ Connected via ssh tunnel · rtorrent 0.15.7 / libtorrent 0.15.7 · 18 ms · 412 torrents"
    );
}

/// XXplorer's accent choices in Settings › General: grey by default, a swatch or the theme's
/// own, applied to the palette at once.
#[gpui::test]
fn settings_accent_picker(cx: &mut TestAppContext) {
    use blackbird_app::theme::{Accent, palette};
    let (shell, cx) = setup(cx);
    assert_eq!(shell.read_with(cx, |s, _| s.state.accent), Accent::GRAPHITE);
    cx.simulate_keystrokes("secondary-,");
    cx.run_until_parked();
    let general = cx.debug_bounds("set-nav-General").unwrap();
    cx.simulate_click(general.center(), Modifiers::none());

    // Red, the fourth swatch.
    let red = reveal(cx, "accent-swatch-3");
    cx.simulate_click(red.center(), Modifiers::none());
    assert_eq!(
        shell.read_with(cx, |s, _| s.state.accent),
        Accent::Custom([0xe5, 0x48, 0x4d])
    );
    let fill = cx.update(|_, cx| palette(cx).accent_fill);
    assert_eq!(fill, gpui::Hsla::from(gpui::rgb(0xe5484d)));

    // The theme's own.
    let theme = reveal(cx, "accent-kind-1");
    cx.simulate_click(theme.center(), Modifiers::none());
    assert_eq!(shell.read_with(cx, |s, _| s.state.accent), Accent::Theme);
    let fill = cx.update(|_, cx| palette(cx).accent_fill);
    let choice = shell.read_with(cx, |s, _| s.state.theme);
    assert_eq!(fill, AppTheme::resolve(choice, true).palette.accent_fill);

    // XXplorer's background tints: Teal, the sixth, darkens the window and leans it teal.
    let before = cx.update(|_, cx| palette(cx).sidebar);
    let teal = reveal(cx, "tint-5");
    cx.simulate_click(teal.center(), Modifiers::none());
    assert_eq!(
        shell.read_with(cx, |s, _| s.state.tint),
        blackbird_app::theme::BackgroundTint::Teal
    );
    assert_ne!(cx.update(|_, cx| palette(cx).sidebar), before);

    // Custom again: the colour last picked, from the colour-code field.
    let custom = reveal(cx, "accent-kind-2");
    cx.simulate_click(custom.center(), Modifiers::none());
    assert_eq!(
        shell.read_with(cx, |s, _| s.state.accent),
        Accent::Custom([0xe5, 0x48, 0x4d])
    );
}
