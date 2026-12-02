// Tags in the console (E29.3, docs/spec/tags.md): validation matching the
// server, the tags in use, and the checkbox menu for the selection.
import type { MenuItem } from "../components/Menu";
import { act } from "./actions";
import { live, selection } from "./app";
import { openDialog } from "./dialogs";

export const maxTags = 32;
export const maxTagLength = 64;

/** Why a tag can't be used, or undefined (the spec's rules). */
export function tagProblem(tag: string): string | undefined {
  const length = [...tag].length;
  if (length === 0) return "Enter a tag";
  if (length > maxTagLength) return `Keep tags to ${maxTagLength} characters`;
  if (tag.trim() !== tag) return "Tags can't start or end with a space";
  if (tag.includes(",")) return "Tags can't contain commas";
  if ([...tag].some((c) => c.charCodeAt(0) < 32 || c.charCodeAt(0) === 127)) return "Tags can't contain control characters";
  return undefined;
}

/** Splits comma-separated input into tags, trimming each and dropping empties. */
export function parseTagInput(text: string): string[] {
  return [...new Set(text.split(",").map((t) => t.trim()).filter(Boolean))];
}

/** Every tag some torrent has, sorted case-insensitively. */
export function knownTags(): string[] {
  const store = live.store;
  const seen = new Set<number>();
  const tags = new Set<string>();
  for (const slot of store.slots()) {
    const index = store.tags[slot];
    if (seen.has(index)) continue;
    seen.add(index);
    for (const tag of store.tagsOf(slot)) tags.add(tag);
  }
  return [...tags].sort((a, b) => a.toLowerCase().localeCompare(b.toLowerCase()) || a.localeCompare(b));
}

/** How a tag sits on the selection: on every torrent, some, or none. */
export function tagState(): Map<string, boolean | "mixed"> {
  const store = live.store;
  const counts = new Map<string, number>();
  let total = 0;
  for (const hash of selection.selectedHashes()) {
    const slot = store.slotOf(hash);
    if (slot === undefined) continue;
    total++;
    for (const tag of store.tagsOf(slot)) counts.set(tag, (counts.get(tag) ?? 0) + 1);
  }
  const out = new Map<string, boolean | "mixed">();
  for (const tag of knownTags()) {
    const n = counts.get(tag) ?? 0;
    out.set(tag, n === 0 ? false : n === total ? true : "mixed");
  }
  return out;
}

/** Tags ▸: a checkbox per tag (mixed for a partial selection), then New tag… */
export function tagMenuItems(prefix = ""): MenuItem[] {
  const state = tagState();
  return [
    ...[...state].map(([tag, checked]) => ({
      id: `${prefix}${tag}`,
      label: tag,
      checked,
      // Checked everywhere removes it; otherwise it goes on every selected torrent.
      onSelect: () => act(checked === true ? "remove_tags" : "add_tags", { tags: [tag] }),
    })),
    { id: `${prefix}new`, label: "New tag…", separator: state.size > 0, onSelect: () => openDialog({ kind: "tag" }) },
  ];
}
