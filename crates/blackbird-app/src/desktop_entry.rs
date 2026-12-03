//! The app's icon on Linux desktops. A Wayland compositor has no window icon to read: it finds
//! the `.desktop` file named after the window's app ID (`blackbird`) and shows that file's icon.
//! Packages and `make install` install both; a binary run from a build folder or an AppImage has
//! neither, and its window gets the compositor's generic icon. So at startup, when no
//! `blackbird.desktop` is installed, the app writes its own into the user's data folder
//! (`~/.local/share`), with the icons, pointing at the running binary. A file the app wrote is
//! marked and kept up to date; one installed any other way is left alone.

use std::io;
use std::path::{Path, PathBuf};

macro_rules! icon {
    ($size:literal) => {
        (
            $size,
            include_bytes!(concat!(
                "../../../packaging/linux/icons/blackbird-",
                $size,
                ".png"
            )),
        )
    };
}

/// The icons, as installed by packaging/linux/install.sh.
pub const ICONS: &[(u32, &[u8])] = &[
    icon!(16),
    icon!(32),
    icon!(48),
    icon!(64),
    icon!(128),
    icon!(256),
    icon!(512),
];

const ENTRY: &str = include_str!("../../../packaging/linux/blackbird.desktop");
const MARK: &str = "X-Blackbird-Generated=true";
const NAME: &str = "applications/blackbird.desktop";

/// Registers the running binary with the desktop if nothing else has; logs a failure.
pub fn ensure() {
    let Some(data_home) = dirs::data_dir() else {
        return;
    };
    let data_dirs: Vec<PathBuf> = match std::env::var("XDG_DATA_DIRS") {
        Ok(v) if !v.is_empty() => std::env::split_paths(&v).collect(),
        _ => vec!["/usr/local/share".into(), "/usr/share".into()],
    };
    // An AppImage runs from a temporary mount; the file it was started from stays put.
    let exec = match std::env::var_os("APPIMAGE") {
        Some(p) => PathBuf::from(p),
        None => match std::env::current_exe() {
            Ok(p) => p,
            Err(_) => return,
        },
    };
    match ensure_in(&data_home, &data_dirs, &exec) {
        Ok(true) => tracing::info!(
            "registered {} with the desktop in {}",
            exec.display(),
            data_home.join(NAME).display()
        ),
        Ok(false) => {}
        Err(e) => tracing::warn!("registering the app with the desktop: {e}"),
    }
}

/// Writes `data_home/applications/blackbird.desktop` and the icons unless an entry is
/// installed in `data_dirs` or one not written by the app is in `data_home`. True when it
/// wrote the entry.
pub fn ensure_in(data_home: &Path, data_dirs: &[PathBuf], exec: &Path) -> io::Result<bool> {
    if data_dirs
        .iter()
        .any(|d| d != data_home && d.join(NAME).is_file())
    {
        return Ok(false);
    }
    let path = data_home.join(NAME);
    let existing = std::fs::read_to_string(&path).ok();
    if existing.as_ref().is_some_and(|e| !e.contains(MARK)) {
        return Ok(false);
    }
    for (size, png) in ICONS {
        let icon = data_home.join(format!("icons/hicolor/{size}x{size}/apps/blackbird.png"));
        if std::fs::read(&icon).ok().as_deref() != Some(png) {
            write(&icon, png)?;
        }
    }
    let entry = entry(exec);
    if existing.as_deref() == Some(entry.as_str()) {
        return Ok(false);
    }
    write(&path, entry.as_bytes())?;
    Ok(true)
}

/// packaging/linux/blackbird.desktop, starting `exec` and marked as the app's own.
pub fn entry(exec: &Path) -> String {
    let mut out = String::new();
    for line in ENTRY.lines() {
        match line.strip_prefix("Exec=blackbird-desktop") {
            Some(rest) => out.push_str(&format!("Exec={}{rest}", quote(exec))),
            None => out.push_str(line),
        }
        out.push('\n');
    }
    out.push_str(MARK);
    out.push('\n');
    out
}

/// A path as one argument of an Exec key: quoted, with the characters the spec reserves inside
/// quotes escaped, then backslashes escaped again as the key is a string value.
fn quote(path: &Path) -> String {
    let mut s = String::from("\"");
    for c in path.to_string_lossy().chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            s.push('\\');
        }
        s.push(c);
    }
    s.push('"');
    s.replace('\\', "\\\\")
}

/// Writes through a temporary file renamed into place, so a reader never sees half a file.
fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path.parent().expect("a file in a folder");
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(
        ".{}.tmp",
        path.file_name().unwrap_or_default().to_string_lossy()
    ));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_entry_and_icons_then_keeps_them_current() {
        let home = tempfile::tempdir().unwrap();
        let data = home.path().join("data");
        let exec = Path::new("/opt/my builds/blackbird-desktop");
        assert!(ensure_in(&data, &[], exec).unwrap());
        let text = std::fs::read_to_string(data.join(NAME)).unwrap();
        assert!(text.contains("Exec=\"/opt/my builds/blackbird-desktop\" %U\n"));
        assert!(text.contains("Icon=blackbird\n"));
        assert!(text.ends_with(&format!("{MARK}\n")));
        for (size, png) in ICONS {
            let icon = data.join(format!("icons/hicolor/{size}x{size}/apps/blackbird.png"));
            assert_eq!(std::fs::read(icon).unwrap(), *png);
        }
        // Unchanged: nothing to write. A moved binary: the entry follows it.
        assert!(!ensure_in(&data, &[], exec).unwrap());
        assert!(ensure_in(&data, &[], Path::new("/usr/local/bin/blackbird-desktop")).unwrap());
        assert!(
            std::fs::read_to_string(data.join(NAME))
                .unwrap()
                .contains("Exec=\"/usr/local/bin/blackbird-desktop\" %U")
        );
    }

    #[test]
    fn leaves_installed_entries_alone() {
        let home = tempfile::tempdir().unwrap();
        let data = home.path().join("data");
        let system = home.path().join("usr/share");
        let exec = Path::new("/tmp/blackbird-desktop");

        // A package's entry: nothing is written.
        std::fs::create_dir_all(system.join("applications")).unwrap();
        std::fs::write(system.join(NAME), ENTRY).unwrap();
        assert!(!ensure_in(&data, std::slice::from_ref(&system), exec).unwrap());
        assert!(!data.join(NAME).exists());

        // `make install PREFIX=~/.local`: its entry is kept as it is.
        std::fs::create_dir_all(data.join("applications")).unwrap();
        std::fs::write(data.join(NAME), ENTRY).unwrap();
        assert!(!ensure_in(&data, std::slice::from_ref(&data), exec).unwrap());
        assert_eq!(std::fs::read_to_string(data.join(NAME)).unwrap(), ENTRY);
    }

    #[test]
    fn quotes_reserved_characters() {
        assert_eq!(quote(Path::new("/a b/c")), "\"/a b/c\"");
        assert_eq!(quote(Path::new("/a$b")), "\"/a\\\\$b\"");
    }
}
