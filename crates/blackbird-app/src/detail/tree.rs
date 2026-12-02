//! The Files tab's tree (plan E7.4): folders aggregate size, progress and priority, and the
//! visible rows are a flattened walk over expanded folders, so 10k files stay cheap.

use std::collections::{BTreeMap, HashSet};

use blackbird_core::rows::FileRow;
use rtorrent_rpc::cmd::FilePriority;

/// One node: a file (by its index in rtorrent's file list) or a folder.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub name: String,
    /// `a/b/c` from the torrent root; folders and files alike.
    pub path: String,
    pub depth: usize,
    pub kind: Kind,
    pub size: u64,
    pub chunks: u64,
    pub done_chunks: u64,
    /// `None` for a folder with mixed priorities.
    pub priority: Option<FilePriority>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    File(usize),
    /// Child node indices, folders first, then by name.
    Folder(Vec<usize>),
}

impl Node {
    pub fn progress(&self) -> f32 {
        if self.chunks == 0 {
            0.0
        } else {
            self.done_chunks as f32 / self.chunks as f32
        }
    }

    /// Bytes still to download, estimated from chunks.
    pub fn remaining(&self) -> u64 {
        if self.chunks == 0 {
            return 0;
        }
        let left = self.chunks.saturating_sub(self.done_chunks);
        (self.size as u128 * left as u128 / self.chunks as u128) as u64
    }

    pub fn is_folder(&self) -> bool {
        matches!(self.kind, Kind::Folder(_))
    }
}

/// The whole tree plus which folders are expanded.
#[derive(Debug, Default)]
pub struct FileTree {
    pub nodes: Vec<Node>,
    /// Top-level node indices.
    roots: Vec<usize>,
    /// Folder paths that are collapsed (everything starts expanded).
    collapsed: HashSet<String>,
    /// The visible rows (node indices), rebuilt when the tree or expansion changes.
    visible: Vec<usize>,
}

pub fn priority_of(p: i64) -> FilePriority {
    match p {
        0 => FilePriority::Skip,
        2 => FilePriority::High,
        _ => FilePriority::Normal,
    }
}

impl FileTree {
    /// Build from rtorrent's file list, keeping the collapsed folders of `prev`.
    pub fn build(files: &[FileRow], prev: Option<&FileTree>) -> Self {
        #[derive(Default)]
        struct Dir {
            dirs: BTreeMap<String, Dir>,
            files: Vec<(String, usize)>,
        }
        let mut root = Dir::default();
        for (i, f) in files.iter().enumerate() {
            let mut parts: Vec<&str> = f.path.split('/').filter(|s| !s.is_empty()).collect();
            let name = parts.pop().unwrap_or("").to_owned();
            let mut d = &mut root;
            for part in parts {
                d = d.dirs.entry(part.to_owned()).or_default();
            }
            d.files.push((name, i));
        }
        let mut tree = FileTree {
            collapsed: prev.map(|p| p.collapsed.clone()).unwrap_or_default(),
            ..Default::default()
        };
        fn add(
            tree: &mut FileTree,
            files: &[FileRow],
            d: Dir,
            prefix: &str,
            depth: usize,
        ) -> Vec<usize> {
            let mut out = Vec::new();
            for (name, sub) in d.dirs {
                let path = if prefix.is_empty() {
                    name.clone()
                } else {
                    format!("{prefix}/{name}")
                };
                let at = tree.nodes.len();
                tree.nodes.push(Node {
                    name,
                    path: path.clone(),
                    depth,
                    kind: Kind::Folder(Vec::new()),
                    size: 0,
                    chunks: 0,
                    done_chunks: 0,
                    priority: None,
                });
                let children = add(tree, files, sub, &path, depth + 1);
                let (mut size, mut chunks, mut done) = (0, 0, 0);
                let mut prio: Option<Option<FilePriority>> = None;
                for &c in &children {
                    let n = &tree.nodes[c];
                    size += n.size;
                    chunks += n.chunks;
                    done += n.done_chunks;
                    prio = Some(match prio {
                        None => n.priority,
                        Some(p) if p == n.priority => p,
                        Some(_) => None,
                    });
                }
                let node = &mut tree.nodes[at];
                node.kind = Kind::Folder(children);
                (node.size, node.chunks, node.done_chunks, node.priority) =
                    (size, chunks, done, prio.flatten());
                out.push(at);
            }
            let mut files_here = d.files;
            files_here.sort_by(|a, b| a.0.cmp(&b.0));
            for (name, i) in files_here {
                let f = &files[i];
                let path = if prefix.is_empty() {
                    name.clone()
                } else {
                    format!("{prefix}/{name}")
                };
                out.push(tree.nodes.len());
                tree.nodes.push(Node {
                    name,
                    path,
                    depth,
                    kind: Kind::File(i),
                    size: f.size_bytes,
                    chunks: f.size_chunks,
                    done_chunks: f.completed_chunks.min(f.size_chunks),
                    priority: Some(priority_of(f.priority)),
                });
            }
            out
        }
        tree.roots = add(&mut tree, files, root, "", 0);
        tree.relayout();
        tree
    }

    fn relayout(&mut self) {
        let mut visible = Vec::with_capacity(self.nodes.len());
        let mut stack: Vec<usize> = self.roots.iter().rev().copied().collect();
        while let Some(i) = stack.pop() {
            visible.push(i);
            if let Kind::Folder(children) = &self.nodes[i].kind
                && !self.collapsed.contains(&self.nodes[i].path)
            {
                stack.extend(children.iter().rev().copied());
            }
        }
        self.visible = visible;
    }

    pub fn len(&self) -> usize {
        self.visible.len()
    }

    pub fn is_empty(&self) -> bool {
        self.visible.is_empty()
    }

    /// The node shown in visible row `row`.
    pub fn row(&self, row: usize) -> Option<(usize, &Node)> {
        self.visible.get(row).map(|&i| (i, &self.nodes[i]))
    }

    pub fn is_expanded(&self, node: usize) -> bool {
        !self.collapsed.contains(&self.nodes[node].path)
    }

    pub fn toggle(&mut self, node: usize) {
        if !self.nodes[node].is_folder() {
            return;
        }
        let path = self.nodes[node].path.clone();
        if !self.collapsed.remove(&path) {
            self.collapsed.insert(path);
        }
        self.relayout();
    }

    /// rtorrent file indices under the given nodes (folders expand to all their files).
    pub fn file_indices(&self, nodes: &[usize]) -> Vec<usize> {
        let mut out = Vec::new();
        let mut stack: Vec<usize> = nodes.to_vec();
        while let Some(i) = stack.pop() {
            match &self.nodes[i].kind {
                Kind::File(f) => out.push(*f),
                Kind::Folder(c) => stack.extend(c),
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, size: u64, chunks: u64, done: u64, priority: i64) -> FileRow {
        FileRow {
            path: path.into(),
            size_bytes: size,
            size_chunks: chunks,
            completed_chunks: done,
            priority,
        }
    }

    fn names(t: &FileTree) -> Vec<String> {
        (0..t.len())
            .map(|r| {
                let (_, n) = t.row(r).unwrap();
                format!("{}{}", "  ".repeat(n.depth), n.name)
            })
            .collect()
    }

    #[test]
    fn builds_folders_with_aggregates() {
        let files = vec![
            file("S01/e02.mkv", 200, 2, 2, 1),
            file("S01/e01.mkv", 100, 1, 0, 1),
            file("readme.txt", 10, 1, 1, 0),
            file("S01/subs/en.srt", 1, 1, 1, 2),
        ];
        let mut t = FileTree::build(&files, None);
        assert_eq!(
            names(&t),
            vec![
                "S01",
                "  subs",
                "    en.srt",
                "  e01.mkv",
                "  e02.mkv",
                "readme.txt"
            ]
        );
        let (s01, n) = t.row(0).unwrap();
        assert_eq!((n.size, n.chunks, n.done_chunks), (301, 4, 3));
        assert_eq!(n.priority, None, "mixed priorities");
        assert_eq!(t.row(1).unwrap().1.priority, Some(FilePriority::High));
        assert_eq!(t.file_indices(&[s01]), vec![0, 1, 3]);
        // Collapsing survives a rebuild.
        t.toggle(s01);
        assert_eq!(names(&t), vec!["S01", "readme.txt"]);
        let t2 = FileTree::build(&files, Some(&t));
        assert_eq!(t2.len(), 2);
        assert!(!t2.is_expanded(t2.row(0).unwrap().0));
    }

    #[test]
    fn single_file_is_a_flat_row_and_remaining_is_estimated() {
        let t = FileTree::build(&[file("ubuntu.iso", 1000, 10, 4, 1)], None);
        assert_eq!(t.len(), 1);
        let n = t.row(0).unwrap().1;
        assert_eq!((n.remaining(), n.progress()), (600, 0.4));
    }

    #[test]
    fn ten_thousand_files_build_fast() {
        let files: Vec<FileRow> = (0..10_000)
            .map(|i| file(&format!("d{}/s{}/f{i}.bin", i % 50, i % 7), 1, 1, 0, 1))
            .collect();
        let t0 = std::time::Instant::now();
        let t = FileTree::build(&files, None);
        assert_eq!(t.file_indices(&[t.row(0).unwrap().0]).len(), 200);
        assert!(
            t0.elapsed() < std::time::Duration::from_millis(200),
            "{:?}",
            t0.elapsed()
        );
    }
}
