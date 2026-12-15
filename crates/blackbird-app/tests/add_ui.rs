//! The Add dialog's file tree and duplicate handling (plan E6.1).

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::rc::Rc;

use blackbird_app::add_dialog::{AddContext, AddDialog, AddEvent, AddItem, Mode};
use blackbird_app::theme::{AppTheme, ThemeChoice};
use blackbird_core::bencode::Bencode;
use blackbird_core::torrent::TorrentInfo;
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext};
use rtorrent_rpc::cmd::{FilePriority, LoadOption};

/// A multi-file torrent: `disc1/a.flac`, `disc1/b.flac`, `cover.jpg`.
fn torrent() -> (Vec<u8>, TorrentInfo) {
    let file = |path: &[&str], len: i64| {
        Bencode::dict([
            ("length", Bencode::Int(len)),
            (
                "path",
                Bencode::List(path.iter().map(|p| Bencode::str(p)).collect()),
            ),
        ])
    };
    let info = Bencode::dict([
        (
            "files",
            Bencode::List(vec![
                file(&["disc1", "a.flac"], 10),
                file(&["disc1", "b.flac"], 20),
                file(&["cover.jpg"], 5),
            ]),
        ),
        ("name", Bencode::str("album")),
        ("piece length", Bencode::Int(16384)),
        ("pieces", Bencode::Bytes(vec![0; 20])),
    ]);
    let bytes = Bencode::dict([
        ("announce", Bencode::str("https://new.invalid/announce")),
        ("info", info),
    ])
    .encode();
    let info = TorrentInfo::parse(&bytes).unwrap();
    (bytes, info)
}

fn open(
    cx: &mut TestAppContext,
    duplicate: bool,
    count: usize,
) -> (Entity<AddDialog>, &mut VisualTestContext) {
    cx.update(|cx| {
        let theme = AppTheme::resolve(ThemeChoice::Navy, true);
        mkit::core::theme::set_theme(cx, theme.mkit());
        cx.set_global(theme);
    });
    let (bytes, info) = torrent();
    let hash = info.hash;
    let ctx = AddContext {
        categories: vec![],
        category_paths: BTreeMap::new(),
        existing: if duplicate { vec![hash] } else { vec![] },
        local: false,
        default_category: None,
        recent_paths: vec!["/data/music".into()],
        start: true,
        queue: false,
        existing_trackers: if duplicate {
            HashMap::from([(hash, vec!["https://old.invalid/announce".to_owned()])])
        } else {
            HashMap::new()
        },
    };
    let items = vec![
        AddItem::Torrent {
            path: Some(PathBuf::from("album.torrent")),
            bytes,
            info,
        };
        count
    ];
    let (dialog, cx) = cx
        .add_window_view(|window, cx| AddDialog::new(Mode::Files, items, vec![], ctx, window, cx));
    cx.run_until_parked();
    (dialog, cx)
}

#[gpui::test]
fn folder_checkbox_skips_everything_inside(cx: &mut TestAppContext) {
    let (dialog, cx) = open(cx, false, 1);
    // Rows: disc1, a.flac, b.flac, cover.jpg (folders first).
    let check = cx
        .debug_bounds("add-file-check-0")
        .expect("folder checkbox");
    cx.simulate_click(check.center(), Modifiers::none());
    let prios = dialog.read_with(cx, |d, _| d.debug_state().0);
    assert_eq!(
        prios,
        vec![FilePriority::Skip, FilePriority::Skip, FilePriority::Normal]
    );
    // Collapsing the folder hides its files.
    let toggle = cx.debug_bounds("add-file-toggle-0").unwrap();
    cx.simulate_click(toggle.center(), Modifiers::none());
    assert!(cx.debug_bounds("add-file-check-3").is_none());
}

#[gpui::test]
fn duplicates_offer_to_merge_new_trackers(cx: &mut TestAppContext) {
    let (dialog, cx) = open(cx, true, 1);
    let add = cx.debug_bounds("add-ok").unwrap();
    cx.simulate_click(add.center(), Modifiers::none());
    assert_eq!(
        dialog.read_with(cx, |d, _| d.debug_state().1),
        1,
        "one torrent has a new tracker"
    );
    assert!(
        cx.debug_bounds("add-merge").is_some(),
        "Merge trackers is offered"
    );
}

#[gpui::test]
fn backspace_edits_save_path_for_a_batch(cx: &mut TestAppContext) {
    cx.update(|cx| {
        blackbird_app::actions::bind(cx);
        blackbird_app::prompt::bind(cx);
        cx.bind_keys(mkit::text_field::default_key_bindings());
    });
    let (dialog, cx) = open(cx, false, 10);
    let directories = Rc::new(RefCell::new(Vec::new()));
    let seen = directories.clone();
    cx.update(|_, cx| {
        cx.subscribe(&dialog, move |_, event: &AddEvent, _| {
            if let AddEvent::Add(requests, _) = event {
                seen.borrow_mut().extend(
                    requests
                        .iter()
                        .flat_map(|request| &request.options)
                        .filter_map(|option| match option {
                            LoadOption::Directory(path) => Some(path.clone()),
                            _ => None,
                        }),
                );
            }
        })
        .detach();
    });

    cx.simulate_input("/downloads/PS2x");
    cx.simulate_keystrokes("backspace enter");

    assert_eq!(*directories.borrow(), vec!["/downloads/PS2"; 10]);
}
