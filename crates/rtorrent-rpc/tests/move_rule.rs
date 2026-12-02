//! The move rule must match the web server's, line for line (docs/spec/move-rule.*).

use rtorrent_rpc::move_rule;

#[test]
fn methods_and_handlers_match_the_shared_spec() {
    let mut got = String::new();
    for (name, body) in move_rule::methods() {
        got += &format!("{name}\t{body}\n");
    }
    for (event, command) in move_rule::handlers() {
        got += &format!("{event} {}\t{command}\n", move_rule::HANDLER);
    }
    let want = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/spec/move-rule.txt"
    ))
    .unwrap();
    assert_eq!(got, want);
}

#[test]
fn rc_matches_the_shared_spec() {
    let want = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/spec/move-rule.rc"
    ))
    .unwrap();
    assert_eq!(move_rule::rc("/downloads/completed/{label}"), want);
    assert_eq!(move_rule::rc(""), "");
}

#[test]
fn templates() {
    for (template, want) in [
        ("", ("", "", false)),
        (
            "/downloads/completed/{label}",
            ("/downloads/completed/", "", true),
        ),
        ("/downloads/{label}/done", ("/downloads/", "/done", true)),
        ("/downloads/completed", ("/downloads/completed", "", false)),
    ] {
        let (prefix, suffix, label) = move_rule::split_template(template).unwrap();
        assert_eq!(
            (prefix.as_str(), suffix.as_str(), label),
            want,
            "{template}"
        );
        assert_eq!(move_rule::template_of(&prefix, &suffix, label), template);
    }
    for bad in [
        "relative/{label}",
        "/a/{label}/{label}",
        "/a/../b",
        "/a/{lab}",
        "/a/b/",
    ] {
        assert!(move_rule::split_template(bad).is_err(), "{bad}");
    }
}
