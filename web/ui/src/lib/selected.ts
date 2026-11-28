// Facts about the selection for the confirmation dialogs.
import { live, selection, view } from "./app";

/** Where a torrent's data is: its own folder when the directory is named after it, else directory/name. */
export function dataPathOf(slot: number): string {
  const store = live.store;
  const dir = store.directoryOf(slot);
  const name = store.name[slot];
  if (!dir) return name;
  if (dir.split("/").pop() === name) return dir;
  return `${dir.replace(/\/$/, "")}/${name}`;
}

/** The folder a torrent's data sits in (where a move starts from). */
export function parentOf(slot: number): string {
  const path = dataPathOf(slot);
  const cut = path.lastIndexOf("/");
  return cut > 0 ? path.slice(0, cut) : "/";
}

export interface Summary {
  count: number;
  size: number;
  hashes: string[];
  paths: string[];
}

export function summary(): Summary {
  const store = live.store;
  const hashes = selection.selectedHashes();
  let size = 0;
  const paths: string[] = [];
  for (const hash of hashes) {
    const slot = store.slotOf(hash);
    if (slot === undefined) continue;
    size += store.size[slot];
    if (paths.length < 5) paths.push(dataPathOf(slot));
  }
  return { count: hashes.length, size, hashes, paths };
}

/** The row to select once the selection is gone: the next unselected row below it, else above. */
export function rowAfterRemoval(): string | null {
  let last = -1;
  let first = -1;
  for (let i = 0; i < view.length; i++) {
    if (selection.isSelected(view.order[i])) {
      if (first < 0) first = i;
      last = i;
    }
  }
  if (last < 0) return null;
  for (let i = last + 1; i < view.length; i++) if (!selection.isSelected(view.order[i])) return live.store.hash[view.order[i]];
  for (let i = first - 1; i >= 0; i--) if (!selection.isSelected(view.order[i])) return live.store.hash[view.order[i]];
  return null;
}
