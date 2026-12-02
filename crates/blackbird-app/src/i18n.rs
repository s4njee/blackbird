//! The string catalog (plan E11.3). Every user-facing string goes through [`tr`] (or
//! [`trf`] when it has values in it). The English text is its own key, gettext-style, so
//! 1.0 needs no catalog file; a translation is a TOML file mapping English to the target
//! language, loaded with [`load`]:
//!
//! ```toml
//! "Add torrent file" = "Torrent-Datei hinzufügen"
//! "Moved {n} torrents to {name}" = "{n} Torrents nach {name} verschoben"
//! ```

use std::collections::HashMap;
use std::sync::OnceLock;

static CATALOG: OnceLock<HashMap<String, &'static str>> = OnceLock::new();

/// Load a translation (once, at startup). Unknown keys fall back to English.
pub fn load(path: &std::path::Path) -> Result<usize, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let table: HashMap<String, String> = toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let n = table.len();
    // Translations live for the whole run, so leaking them gives `&'static str`s.
    let catalog = table.into_iter().map(|(k, v)| (k, &*Box::leak(v.into_boxed_str()))).collect();
    CATALOG.set(catalog).map_err(|_| "a translation is already loaded".to_owned())?;
    Ok(n)
}

/// The text for `english` in the current language.
pub fn tr(english: &'static str) -> &'static str {
    CATALOG.get().and_then(|c| c.get(english).copied()).unwrap_or(english)
}

/// [`tr`], then fill `{name}` placeholders. Values are formatted by the caller, so number
/// and size formatting stays in one place (`blackbird_core::format`).
pub fn trf(english: &'static str, args: &[(&str, &dyn std::fmt::Display)]) -> String {
    let mut out = tr(english).to_owned();
    for (name, value) in args {
        out = out.replace(&format!("{{{name}}}"), &value.to_string());
    }
    out
}

/// English plural helper: `plural(n, "torrent", "torrents")`, both through the catalog.
pub fn plural(n: usize, one: &'static str, many: &'static str) -> &'static str {
    if n == 1 { tr(one) } else { tr(many) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_is_the_default_and_placeholders_fill() {
        assert_eq!(tr("Add torrent file"), "Add torrent file");
        assert_eq!(trf("Moved {n} {what} to {name}", &[("n", &3), ("what", &plural(3, "torrent", "torrents")), ("name", &"Media")]), "Moved 3 torrents to Media");
        assert_eq!(plural(1, "torrent", "torrents"), "torrent");
    }

    #[test]
    fn bad_translation_files_are_reported() {
        let dir = tempfile::tempdir().unwrap();
        let bad = dir.path().join("bad.toml");
        std::fs::write(&bad, "this is = not toml =").unwrap();
        assert!(load(&bad).is_err());
        assert!(load(&dir.path().join("missing.toml")).is_err());
    }
}
