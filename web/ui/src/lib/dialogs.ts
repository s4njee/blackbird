// Which action dialog is open. One at a time; the shell draws it, so any
// button, menu, shortcut or route can open one.
import { createSignal } from "solid-js";
import type { Targets } from "./live/protocol";

export type AddMode = "magnet" | "file";

export type Dialog =
  | { kind: "recheck"; targets: Targets; downloading: number }
  | { kind: "remove"; withData: boolean }
  | { kind: "move" }
  | { kind: "label"; name?: string }
  | { kind: "shortcuts" }
  | { kind: "tag" }
  | { kind: "limits" }
  | { kind: "add"; mode: AddMode; uris?: string; files?: File[] };

const [dialog, setDialog] = createSignal<Dialog | null>(null, { ownedWrite: true });
export { dialog };

export function openDialog(next: Dialog) {
  setDialog(next);
}

export function closeDialog() {
  setDialog(null);
}

export interface AddChange {
  mode?: AddMode;
  uris?: string;
  files?: File[];
}

let addOpen: ((change: AddChange) => void) | null = null;

/** The open Add dialog takes later drops and pastes through this. */
export function onAddChange(handler: ((change: AddChange) => void) | null) {
  addOpen = handler;
}

/** Opens Add torrent, or adds to it when it is already open (a second drop or paste). */
export function openAdd(change: AddChange) {
  if (addOpen && dialog()?.kind === "add") {
    addOpen(change);
    return;
  }
  setDialog({ kind: "add", mode: change.mode ?? (change.files?.length ? "file" : "magnet"), uris: change.uris, files: change.files });
}

/** Magnet links and .torrent URLs in pasted text, one per line. */
export function linksIn(text: string): string[] {
  return text
    .split(/\s+/)
    .map((s) => s.trim().replace(/[),.;:!?\]>"']+$/, ""))
    .filter((s) => /^magnet:\?/i.test(s) || /^https?:\/\/\S+\.torrent(\?\S*)?$/i.test(s));
}
