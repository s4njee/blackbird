// The Files tab's tree (E20.2): folders from the file paths, with sizes,
// progress and priority rolled up, flattened to the rows that are open.
import type { File } from "../../../lib/live/protocol";

export type Priority = File["priority"] | "mixed";

export interface FileNode {
  /** Unique key: the folder or file path. */
  key: string;
  name: string;
  depth: number;
  /** The file's index for rtorrent, or -1 for a folder. */
  index: number;
  size: number;
  done: number;
  priority: Priority;
  /** Indexes of every file at or below this node. */
  files: number[];
  children: FileNode[];
}

/** Builds the tree. A single-file torrent (or one without folders) is a flat list. */
export function buildTree(files: readonly File[]): FileNode[] {
  const roots: FileNode[] = [];
  const folders = new Map<string, FileNode>();
  files.forEach((file, index) => {
    const parts = file.path.split("/").filter(Boolean);
    let siblings = roots;
    let path = "";
    for (let depth = 0; depth < parts.length - 1; depth++) {
      path = path ? `${path}/${parts[depth]}` : parts[depth];
      let folder = folders.get(path);
      if (!folder) {
        folder = { key: `${path}/`, name: parts[depth], depth, index: -1, size: 0, done: 0, priority: file.priority, files: [], children: [] };
        folders.set(path, folder);
        siblings.push(folder);
      }
      folder.size += file.size;
      folder.done += file.done;
      folder.files.push(index);
      if (folder.priority !== file.priority) folder.priority = "mixed";
      siblings = folder.children;
    }
    const name = parts[parts.length - 1] ?? file.path;
    siblings.push({ key: file.path, name, depth: Math.max(0, parts.length - 1), index, size: file.size, done: file.done, priority: file.priority, files: [index], children: [] });
  });
  return roots;
}

/** Rows to draw: every node whose folders are all open. */
export function flatten(nodes: readonly FileNode[], collapsed: ReadonlySet<string>, out: FileNode[] = []): FileNode[] {
  for (const node of nodes) {
    out.push(node);
    if (node.children.length && !collapsed.has(node.key)) flatten(node.children, collapsed, out);
  }
  return out;
}
