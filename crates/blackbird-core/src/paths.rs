//! Where a torrent's data lives, and what "remove with data" may delete (plan E6.5).

use std::path::Path;

use crate::InfoHash;
use crate::store::{Store, flag};

/// The file or directory holding a torrent's data. rtorrent's `d.directory.set` appends the
/// name for multi-file torrents, so their `d.directory` *is* the data directory; a
/// single-file torrent's data is `directory/name`.
pub fn data_path(directory: &str, name: &str, multi_file: bool) -> Option<String> {
    let dir = directory.trim_end_matches('/');
    if dir.is_empty() {
        return None;
    }
    Some(if multi_file {
        dir.to_owned()
    } else {
        format!("{dir}/{name}")
    })
}

/// `path` is inside one of `roots` (or is one of them, which is refused separately).
pub fn under_root(path: &str, roots: &[String]) -> bool {
    let p = Path::new(path);
    roots.iter().any(|r| {
        let r = Path::new(r.trim_end_matches('/'));
        p != r && p.starts_with(r)
    })
}

/// Move a file or directory into `to_dir` (created if needed), returning the new path.
/// Renames when possible, otherwise copies and then deletes the source. Refuses to
/// overwrite.
pub fn move_local(from: &Path, to_dir: &Path) -> std::io::Result<std::path::PathBuf> {
    use std::io::{Error, ErrorKind};
    let name = from
        .file_name()
        .ok_or_else(|| Error::new(ErrorKind::InvalidInput, "nothing to move"))?;
    std::fs::create_dir_all(to_dir)?;
    let dest = to_dir.join(name);
    if dest.exists() {
        return Err(Error::new(
            ErrorKind::AlreadyExists,
            format!("{} already exists", dest.display()),
        ));
    }
    match std::fs::rename(from, &dest) {
        Ok(()) => return Ok(dest),
        Err(e) if e.kind() != ErrorKind::CrossesDevices => return Err(e),
        Err(_) => {}
    }
    if let Err(e) = copy_all(from, &dest) {
        let _ = if dest.is_dir() {
            std::fs::remove_dir_all(&dest)
        } else {
            std::fs::remove_file(&dest)
        };
        return Err(e);
    }
    if from.is_dir() {
        std::fs::remove_dir_all(from)
    } else {
        std::fs::remove_file(from)
    }?;
    Ok(dest)
}

fn copy_all(from: &Path, to: &Path) -> std::io::Result<()> {
    if from.is_dir() {
        std::fs::create_dir(to)?;
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            copy_all(&entry.path(), &to.join(entry.file_name()))?;
        }
        Ok(())
    } else {
        std::fs::copy(from, to).map(|_| ())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeletePlan {
    /// Paths that may be deleted, one per torrent.
    pub paths: Vec<(InfoHash, String)>,
    /// Torrents whose data won't be deleted, and why.
    pub refused: Vec<(InfoHash, String)>,
    pub total_bytes: u64,
}

/// Work out what removing `targets` with data would delete. Refuses unknown paths, `/` and
/// the home directory, and any path shared with a torrent that is *not* being removed.
pub fn plan_delete(store: &Store, targets: &[InfoHash], home: Option<&Path>) -> DeletePlan {
    let target_set: std::collections::HashSet<InfoHash> = targets.iter().copied().collect();
    let path_of = |id| {
        let (h, c) = (store.hot(id), store.cold(id));
        data_path(&c.directory, &c.name, h.has(flag::MULTI_FILE))
    };
    // Data paths of everything that stays.
    let staying: Vec<String> = store
        .ids()
        .filter(|id| !target_set.contains(&store.cold(*id).hash))
        .filter_map(path_of)
        .collect();
    let mut plan = DeletePlan::default();
    for hash in targets {
        let Some(id) = store.id(hash) else { continue };
        let Some(path) = path_of(id) else {
            plan.refused
                .push((*hash, "its save path isn't known".into()));
            continue;
        };
        let p = Path::new(&path);
        if path == "/" || home.is_some_and(|h| p == h) || p.parent().is_none() {
            plan.refused
                .push((*hash, format!("refusing to delete {path}")));
            continue;
        }
        if let Some(other) = staying
            .iter()
            .find(|o| Path::new(o).starts_with(p) || p.starts_with(Path::new(o.as_str())))
        {
            plan.refused.push((
                *hash,
                format!("{path} is shared with another torrent ({other})"),
            ));
            continue;
        }
        plan.total_bytes += store.hot(id).size;
        plan.paths.push((*hash, path));
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rows::{SlimRow, StaticRow};
    use crate::store::Scope;
    use std::time::Instant;

    #[test]
    fn data_paths() {
        assert_eq!(
            data_path("/d/iso/", "a.iso", false).as_deref(),
            Some("/d/iso/a.iso")
        );
        assert_eq!(
            data_path("/d/media/Show", "Show", true).as_deref(),
            Some("/d/media/Show")
        );
        assert_eq!(data_path("", "x", false), None);
        assert!(under_root("/srv/dl/a.iso", &["/srv/dl".into()]));
        assert!(!under_root("/srv/dl", &["/srv/dl/".into()]));
        assert!(!under_root("/srv/other/a", &["/srv/dl".into()]));
    }

    #[test]
    fn refuses_shared_and_dangerous_paths() {
        let hash = |i: usize| format!("{i:040X}");
        let mut s = Store::default();
        let now = Instant::now();
        s.apply_slim(
            (0..4)
                .map(|i| SlimRow {
                    hash: hash(i),
                    state: 1,
                    open: true,
                    ..Default::default()
                })
                .collect(),
            Scope::All,
            now,
        );
        s.apply_static(
            vec![
                StaticRow {
                    hash: hash(0),
                    name: "a.iso".into(),
                    directory: "/dl".into(),
                    size_bytes: 10,
                    ..Default::default()
                },
                // Multi-file torrent whose directory contains torrent 2's data.
                StaticRow {
                    hash: hash(1),
                    name: "Pack".into(),
                    directory: "/dl/Pack".into(),
                    multi_file: true,
                    size_bytes: 20,
                    ..Default::default()
                },
                StaticRow {
                    hash: hash(2),
                    name: "inner.bin".into(),
                    directory: "/dl/Pack".into(),
                    size_bytes: 5,
                    ..Default::default()
                },
                StaticRow {
                    hash: hash(3),
                    name: "home".into(),
                    directory: "/home/u".into(),
                    multi_file: true,
                    size_bytes: 1,
                    ..Default::default()
                },
            ],
            now,
        );
        let h = |i: usize| hash(i).parse::<InfoHash>().unwrap();
        let plan = plan_delete(&s, &[h(0), h(1), h(3)], Some(Path::new("/home/u")));
        assert_eq!(plan.paths, vec![(h(0), "/dl/a.iso".to_owned())]);
        assert_eq!(plan.total_bytes, 10);
        assert_eq!(plan.refused.len(), 2);
        assert!(
            plan.refused
                .iter()
                .any(|(x, why)| *x == h(1) && why.contains("shared"))
        );
        assert!(
            plan.refused
                .iter()
                .any(|(x, why)| *x == h(3) && why.contains("refusing"))
        );
        // Removing both sharers together is fine.
        let plan = plan_delete(&s, &[h(1), h(2)], None);
        assert_eq!(plan.paths.len(), 2);
    }
}
