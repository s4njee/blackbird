//! Move on complete (plan E26.1, `docs/spec/automation.md`): rtorrent moves a finished
//! torrent's data itself, so it happens without any client. The rule is a set of daemon
//! methods whose bodies never change at runtime (rtorrent can't redefine a method), so the
//! template lives in variables and the method names carry a version. The web server builds
//! the same rule; `docs/spec/move-rule.txt` and `move-rule.rc` keep the two identical.

use crate::{Call, Value};

/// This revision of the rule's methods.
pub const VERSION: &str = "v1";
/// The key of the rule's handlers on rtorrent's events.
pub const HANDLER: &str = "rstorrent_move";

/// A rule method's full name, e.g. `rstorrent.move.v1.target`.
pub fn name(method: &str) -> String {
    format!("rstorrent.move.{VERSION}.{method}")
}

const SCRIPT: &str = r#"set -e; target=$1; source=$2; case "$target" in /*) ;; *) echo "$target is not an absolute path" >&2; exit 1;; esac; mkdir -p "$target"; dest="$target/$(basename "$source")"; test "$source" = "$dest" && exit 0; if test -e "$dest"; then echo "$dest already exists" >&2; exit 1; fi; mv "$source" "$dest""#;

/// Quotes a string for rtorrent's command parser.
fn rc_quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The rule's methods, in install order: (name, body).
pub fn methods() -> Vec<(String, String)> {
    let n = name;
    let (prefix, suffix, label) = (n("prefix"), n("suffix"), n("label"));
    vec![
        (n("target"), format!("if=(d.custom,rstorrent.move_to),(d.custom,rstorrent.move_to),(if,({prefix}),(if,({label}),(cat,({prefix}),(d.custom1),({suffix})),({prefix})),(cat,))")),
        (n("path"), "if=(d.is_multi_file),(d.directory),(cat,(d.directory),/,(d.name))".into()),
        (n("relocated"), "d.directory.set=$d.custom=rstorrent.move_dir ;d.custom.set=rstorrent.moved,$d.custom=rstorrent.move_dir ;d.custom.set=rstorrent.move_error, ;d.custom.set=rstorrent.move_to, ;d.save_full_session=".into()),
        (n("failed"), "d.custom.set=rstorrent.move_error,$d.custom=rstorrent.move_dir ;d.custom.set=rstorrent.move_to, ;d.save_full_session=".into()),
        (n("relocate"), format!("d.stop= ;d.close= ;branch=((execute.nothrow,sh,-c,{},rstorrent-move,(d.custom,rstorrent.move_dir),({}))),(({})),(({}))", rc_quote(SCRIPT), n("path"), n("failed"), n("relocated"))),
        (n("restart"), format!("{}= ;d.start=", n("relocate"))),
        (n("go"), format!("branch=((d.state)),(({})),(({}))", n("restart"), n("relocate"))),
        (n("run"), format!("d.custom.set=rstorrent.move_dir,${}= ;branch=((if,(d.complete),(d.custom,rstorrent.move_dir))),(({}))", n("target"), n("go"))),
    ]
}

/// The rule's handlers: (event, command).
pub fn handlers() -> Vec<(&'static str, String)> {
    let run = name("run");
    vec![
        ("event.download.finished", format!("{run}=")),
        (
            "event.download.hash_done",
            format!("branch=((d.custom,rstorrent.move_to)),(({run}))"),
        ),
    ]
}

/// The calls that install the rule. `method.insert` faults for names that exist already;
/// callers ignore those.
pub fn install() -> Vec<Call> {
    let s = |v: &str| Value::from(v);
    let mut calls = vec![
        Call::new(
            "method.insert",
            vec![s(""), s(&name("prefix")), s("string"), s("")],
        ),
        Call::new(
            "method.insert",
            vec![s(""), s(&name("suffix")), s("string"), s("")],
        ),
        Call::new(
            "method.insert",
            vec![s(""), s(&name("label")), s("value"), Value::Int(0)],
        ),
    ];
    for (method, body) in methods() {
        calls.push(Call::new(
            "method.insert",
            vec![s(""), s(&method), s("simple"), s(&body)],
        ));
    }
    for (event, command) in handlers() {
        calls.push(Call::new(
            "method.set_key",
            vec![s(""), s(event), s(HANDLER), s(&command)],
        ));
    }
    calls
}

/// Checks a template such as `/downloads/completed/{label}` and splits it around `{label}`:
/// (prefix, suffix, has label). An empty template means no moves.
pub fn split_template(template: &str) -> Result<(String, String, bool), String> {
    if template.is_empty() {
        return Ok((String::new(), String::new(), false));
    }
    if template.matches("{label}").count() > 1 {
        return Err("use {label} at most once".into());
    }
    let path = template.replace("{label}", "label");
    let clean = path.starts_with('/')
        && (path == "/" || !path.ends_with('/'))
        && !path.contains("//")
        && !path.split('/').any(|part| part == "." || part == "..")
        && !path.contains(['{', '}', '\0', '\r', '\n']);
    if !clean {
        return Err("expected a clean absolute path, optionally containing {label}".into());
    }
    Ok(match template.split_once("{label}") {
        Some((prefix, suffix)) => (prefix.into(), suffix.into(), true),
        None => (template.into(), String::new(), false),
    })
}

/// Joins the variables back into the template.
pub fn template_of(prefix: &str, suffix: &str, label: bool) -> String {
    match (prefix.is_empty(), label) {
        (true, _) => String::new(),
        (false, true) => format!("{prefix}{{label}}{suffix}"),
        (false, false) => prefix.into(),
    }
}

/// The calls that set the template (after [`install`]).
pub fn template_set(template: &str) -> Result<Vec<Call>, String> {
    let (prefix, suffix, label) = split_template(template)?;
    let s = |v: &str| Value::from(v);
    Ok(vec![
        Call::new(format!("{}.set", name("prefix")), vec![s(""), s(&prefix)]),
        Call::new(format!("{}.set", name("suffix")), vec![s(""), s(&suffix)]),
        Call::new(
            format!("{}.set", name("label")),
            vec![s(""), Value::Int(label as i64)],
        ),
    ])
}

/// The calls that read the template back: prefix, suffix, label. A fault means the rule
/// isn't installed (no template).
pub fn template_read() -> Vec<Call> {
    ["prefix", "suffix", "label"]
        .iter()
        .map(|v| Call::new(name(v), vec![Value::from("")]))
        .collect()
}

/// The rule and template as `.rtorrent.rc` lines, so it survives a daemon restart.
pub fn rc(template: &str) -> String {
    let Ok((prefix, suffix, label)) = split_template(template) else {
        return String::new();
    };
    if prefix.is_empty() {
        return String::new();
    }
    let mut lines = vec![
        format!(
            "method.insert = {}, string, {}",
            name("prefix"),
            rc_quote(&prefix)
        ),
        format!(
            "method.insert = {}, string, {}",
            name("suffix"),
            rc_quote(&suffix)
        ),
        format!("method.insert = {}, value, {}", name("label"), label as i64),
    ];
    for (method, body) in methods() {
        lines.push(format!(
            "method.insert = {method}, simple, {}",
            rc_quote(&body)
        ));
    }
    for (event, command) in handlers() {
        lines.push(format!(
            "method.set_key = {event}, {HANDLER}, {}",
            rc_quote(&command)
        ));
    }
    lines.join("\n") + "\n"
}
