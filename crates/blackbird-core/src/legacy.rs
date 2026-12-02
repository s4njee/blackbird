//! The rename from rstorrent to Blackbird (plan E33.1). Settings made under the old name keep
//! working: `RSTORRENT_*` environment variables are read as `BLACKBIRD_*`, the old config,
//! state and data folders (`<base>/rstorrent`) are copied to the new ones ([`folder`]) on first
//! start, and keyring entries are
//! copied on first use ([`crate::KeyringStore`]).
//!
//! The `rstorrent.*` keys stored inside rtorrent (tags, limits, the queue, the move rule) are a
//! wire format shared with the web server and keep their names.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The folder and keyring name before the rename.
pub const OLD_NAME: &str = "rstorrent";
/// The keyring service name now, and the shared folder name: the web server keeps its files
/// directly in `blackbird/` folders, the desktop app in `blackbird/desktop/` (E33.2).
pub const NAME: &str = "blackbird";

/// The desktop app's folder below a platform folder (config, state or local data):
/// `<base>/blackbird/desktop`.
pub fn folder(base: &Path) -> PathBuf {
    base.join(NAME).join("desktop")
}

const OLD_PREFIX: &str = "RSTORRENT_";
const PREFIX: &str = "BLACKBIRD_";
/// The web server's variables: it renames its own (E33.2).
const WEB_PREFIX: &str = "RSTORRENT_WEB_";

/// An old environment variable to be read under its new name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenamedVar {
    pub old: String,
    pub new: String,
    pub value: OsString,
}

/// The `RSTORRENT_*` variables whose `BLACKBIRD_*` name isn't set. A new name that is set wins.
pub fn renamed_vars(vars: impl IntoIterator<Item = (OsString, OsString)>) -> Vec<RenamedVar> {
    let vars: Vec<(OsString, OsString)> = vars.into_iter().collect();
    let set: std::collections::HashSet<&OsString> = vars.iter().map(|(k, _)| k).collect();
    let mut out: Vec<RenamedVar> = vars
        .iter()
        .filter_map(|(key, value)| {
            let key = key.to_str()?;
            let rest = key.strip_prefix(OLD_PREFIX)?;
            if key.starts_with(WEB_PREFIX) || rest.is_empty() {
                return None;
            }
            let new = format!("{PREFIX}{rest}");
            (!set.contains(&OsString::from(&new))).then(|| RenamedVar {
                old: key.to_owned(),
                new,
                value: value.clone(),
            })
        })
        .collect();
    out.sort_by(|a, b| a.old.cmp(&b.old));
    out
}

/// Sets `BLACKBIRD_X` from each `RSTORRENT_X` that has no new name set, and returns what it
/// renamed so the caller can log a warning once logging is up.
///
/// Call it first thing in `main`, before any other thread starts: it changes the process
/// environment.
pub fn adopt_env() -> Vec<RenamedVar> {
    let renamed = renamed_vars(std::env::vars_os());
    for var in &renamed {
        // SAFETY: called at the start of `main`, before the program starts other threads, so
        // nothing reads the environment concurrently.
        unsafe { std::env::set_var(&var.new, &var.value) };
    }
    renamed
}

/// Everything a program does at start-up for the rename: [`adopt_env`], then
/// [`migrate_folders`] over [`default_bases`]. Returns one message per thing it did, for the
/// caller to log or print. Call it first thing in `main`, before any other thread starts.
pub fn start() -> Vec<String> {
    let mut out: Vec<String> = adopt_env()
        .into_iter()
        .map(|var| {
            format!(
                "{} is now {}; reading the old name for now",
                var.old, var.new
            )
        })
        .collect();
    out.extend(
        migrate_folders(&default_bases())
            .iter()
            .map(ToString::to_string),
    );
    out
}

/// The platform folders that held `rstorrent/` before the rename: config (profiles), state (UI
/// state, crash reports, the event log) and local data (the event log on macOS).
pub fn default_bases() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for base in [
        dirs::config_dir(),
        dirs::state_dir(),
        dirs::data_local_dir(),
    ]
    .into_iter()
    .flatten()
    {
        if !out.contains(&base) {
            out.push(base);
        }
    }
    out
}

/// What [`migrate_folders`] did with one folder.
#[derive(Debug)]
pub enum Migration {
    Copied {
        from: PathBuf,
        to: PathBuf,
    },
    Failed {
        from: PathBuf,
        to: PathBuf,
        error: std::io::Error,
    },
}

impl std::fmt::Display for Migration {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Migration::Copied { from, to } => write!(
                f,
                "copied {} to {} (rstorrent is now Blackbird; the old folder is left in place)",
                from.display(),
                to.display()
            ),
            Migration::Failed { from, to, error } => write!(
                f,
                "couldn't copy {} to {}: {error}",
                from.display(),
                to.display()
            ),
        }
    }
}

/// Copies `<base>/rstorrent` to `<base>/blackbird/desktop` for each base that has the old
/// folder and not yet the new one. The copy goes to a temporary sibling first and is renamed into place,
/// so an interrupted copy is retried on the next start instead of leaving half a folder.
pub fn migrate_folders(bases: &[PathBuf]) -> Vec<Migration> {
    let mut out = Vec::new();
    for base in bases {
        let from = base.join(OLD_NAME);
        let to = folder(base);
        if !from.is_dir() || to.symlink_metadata().is_ok() {
            continue;
        }
        let parent = base.join(NAME);
        let partial = parent.join(".desktop.migrating");
        let result = (|| {
            std::fs::create_dir_all(&parent)?;
            if partial.symlink_metadata().is_ok() {
                std::fs::remove_dir_all(&partial)?;
            }
            copy_tree(&from, &partial)?;
            std::fs::rename(&partial, &to)
        })();
        out.push(match result {
            Ok(()) => Migration::Copied { from, to },
            Err(error) => {
                let _ = std::fs::remove_dir_all(&partial);
                Migration::Failed { from, to, error }
            }
        });
    }
    out
}

/// Copies a folder with its files' permissions (the config holds no passwords, but the crash
/// and event logs name torrents). Symbolic links are copied as links.
fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir(to)?;
    std::fs::set_permissions(to, std::fs::metadata(from)?.permissions())?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else if kind.is_symlink() {
            #[cfg(unix)]
            std::os::unix::fs::symlink(std::fs::read_link(entry.path())?, &target)?;
        } else {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(list: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
        list.iter()
            .map(|(k, v)| ((*k).into(), (*v).into()))
            .collect()
    }

    #[test]
    fn old_variables_are_read_under_the_new_name_unless_it_is_set() {
        let renamed = renamed_vars(vars(&[
            ("RSTORRENT_CONFIG", "/old/config.toml"),
            ("RSTORRENT_STATE", "/old/state.toml"),
            ("BLACKBIRD_STATE", "/new/state.toml"),
            ("RSTORRENT_WEB_LISTEN", "127.0.0.1:8080"),
            ("RSTORRENT_", "x"),
            ("PATH", "/usr/bin"),
        ]));
        assert_eq!(
            renamed,
            vec![RenamedVar {
                old: "RSTORRENT_CONFIG".into(),
                new: "BLACKBIRD_CONFIG".into(),
                value: "/old/config.toml".into(),
            }]
        );
    }

    #[test]
    fn an_old_folder_is_copied_once_and_kept() {
        let base = tempfile::tempdir().unwrap();
        let old = base.path().join("rstorrent");
        std::fs::create_dir_all(old.join("crash")).unwrap();
        std::fs::write(old.join("config.toml"), "default_profile = \"desktop\"\n").unwrap();
        std::fs::write(old.join("crash/1.txt"), "panic").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let file = old.join("config.toml");
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        }

        let done = migrate_folders(&[base.path().to_path_buf()]);
        assert!(
            matches!(done.as_slice(), [Migration::Copied { .. }]),
            "{done:?}"
        );
        let new = base.path().join("blackbird/desktop");
        assert_eq!(
            std::fs::read_to_string(new.join("config.toml")).unwrap(),
            "default_profile = \"desktop\"\n"
        );
        assert_eq!(
            std::fs::read_to_string(new.join("crash/1.txt")).unwrap(),
            "panic"
        );
        assert!(old.join("config.toml").exists(), "the old folder stays");
        assert!(!base.path().join("blackbird/.desktop.migrating").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(new.join("config.toml"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }

        // The new folder wins from now on: later changes to the old one aren't copied.
        std::fs::write(old.join("config.toml"), "changed").unwrap();
        assert!(migrate_folders(&[base.path().to_path_buf()]).is_empty());
        assert_ne!(
            std::fs::read_to_string(new.join("config.toml")).unwrap(),
            "changed"
        );
    }

    #[test]
    fn nothing_to_do_without_an_old_folder_and_a_partial_copy_is_redone() {
        let base = tempfile::tempdir().unwrap();
        assert!(migrate_folders(&[base.path().to_path_buf()]).is_empty());

        std::fs::create_dir_all(base.path().join("rstorrent")).unwrap();
        std::fs::write(base.path().join("rstorrent/state.toml"), "x").unwrap();
        std::fs::create_dir_all(base.path().join("blackbird/.desktop.migrating")).unwrap();
        std::fs::write(base.path().join("blackbird/.desktop.migrating/stale"), "").unwrap();
        let done = migrate_folders(&[base.path().to_path_buf()]);
        assert!(
            matches!(done.as_slice(), [Migration::Copied { .. }]),
            "{done:?}"
        );
        assert!(base.path().join("blackbird/desktop/state.toml").exists());
        assert!(!base.path().join("blackbird/desktop/stale").exists());
    }
}
