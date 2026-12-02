//! The Remove dialog (plan E6.5): "Don't ask again" only for torrent-only removal, and data
//! deletion that can't be done safely has no confirm button.

use std::cell::RefCell;
use std::rc::Rc;

use blackbird_app::remove_dialog::{RemoveDialog, RemoveEvent, RemoveSummary};
use blackbird_app::theme::{AppTheme, ThemeChoice};
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext};

fn summary(with_data: bool, blocked: Option<&str>) -> RemoveSummary {
    RemoveSummary {
        names: vec!["ubuntu.iso".into()],
        with_data,
        paths: vec!["/data/ubuntu.iso".into()],
        refused: vec![],
        total_bytes: 4 << 30,
        disposal: "moved to the trash",
        blocked: blocked.map(Into::into),
    }
}

type Seen = Rc<RefCell<Vec<(bool, bool)>>>;

fn open(
    cx: &mut TestAppContext,
    s: RemoveSummary,
) -> (Entity<RemoveDialog>, &mut VisualTestContext, Seen) {
    cx.update(|cx| {
        let theme = AppTheme::resolve(ThemeChoice::Navy, true);
        mkit::core::theme::set_theme(cx, theme.mkit());
        cx.set_global(theme);
    });
    let (dialog, cx) = cx.add_window_view(|_, cx| RemoveDialog::new(s, cx));
    let seen: Seen = Rc::default();
    let sink = seen.clone();
    cx.update(|_, cx| {
        cx.subscribe(&dialog, move |_, ev: &RemoveEvent, _| {
            if let RemoveEvent::Confirm {
                with_data,
                dont_ask,
            } = ev
            {
                sink.borrow_mut().push((*with_data, *dont_ask));
            }
        })
        .detach()
    });
    cx.run_until_parked();
    (dialog, cx, seen)
}

#[gpui::test]
fn torrent_only_removal_can_stop_asking(cx: &mut TestAppContext) {
    let (_d, cx, seen) = open(cx, summary(false, None));
    let toggle = cx
        .debug_bounds("remove-dont-ask")
        .expect("don't ask option");
    cx.simulate_click(toggle.center(), Modifiers::none());
    let ok = cx.debug_bounds("remove-ok").expect("confirm button");
    cx.simulate_click(ok.center(), Modifiers::none());
    assert_eq!(*seen.borrow(), vec![(false, true)]);
}

#[gpui::test]
fn data_removal_always_asks(cx: &mut TestAppContext) {
    let (_d, cx, seen) = open(cx, summary(true, None));
    assert!(
        cx.debug_bounds("remove-dont-ask").is_none(),
        "no don't-ask for data"
    );
    let ok = cx.debug_bounds("remove-ok").unwrap();
    cx.simulate_click(ok.center(), Modifiers::none());
    assert_eq!(*seen.borrow(), vec![(true, false)]);
}

#[gpui::test]
fn blocked_data_removal_has_no_confirm(cx: &mut TestAppContext) {
    let (_d, cx, seen) = open(cx, summary(true, Some("no download roots")));
    assert!(cx.debug_bounds("remove-ok").is_none());
    assert!(cx.debug_bounds("remove-cancel").is_some());
    assert!(seen.borrow().is_empty());
}
