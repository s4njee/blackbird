// Torrent actions on the current selection, through /api/v1/torrents/actions.
// Start, pause, stop, recheck, label and priority show at once (WNFR-10):
// the rows are patched locally and the server's next delta confirms them.
// A fault reverts the row, and so does silence: if the server never reports
// the column changing, the patch is undone after a few seconds.
import { toast } from "../components/Toast";
import { api, ApiError } from "./api";
import type { ActionRequest, BatchResult, Magnet, Status, Targets } from "./live/protocol";
import { bit, type ColumnName, type LiveStore } from "./live/store";
import { live, selection } from "./app";
import { openDialog } from "./dialogs";
import { currentPrefs } from "./prefs";
import { rowAfterRemoval } from "./selected";

type Action = ActionRequest["action"];

const verbs: Partial<Record<Action, string>> = {
  start: "Started",
  pause: "Paused",
  stop: "Stopped",
  recheck: "Rechecking",
  reannounce: "Reannouncing",
  force_start: "Force-started",
  set_label: "Labelled",
  set_priority: "Changed the priority of",
  queue_move: "Moved in the queue",
  add_tags: "Tagged",
  remove_tags: "Untagged",
  set_tags: "Retagged",
};

/** How long a local patch waits for the server to confirm it. */
export const confirmWithin = 5000;

interface Patch {
  slot: number;
  hash: string;
  column: ColumnName;
  /** The value to restore, in the store's wire form. */
  before: unknown;
}

/** Local patches that the server hasn't confirmed yet, by "hash/column". */
const pending = new Map<string, Patch>();
let watching: (() => void) | null = null;
let patching = false;

function watch(store: LiveStore) {
  if (watching) return;
  // Any server change to a patched column settles that patch.
  watching = store.subscribe((event) => {
    if (patching) return;
    if (event.type === "reset") {
      pending.clear();
      return;
    }
    for (const [key, patch] of pending) {
      const mask = event.changed.get(patch.slot);
      if (event.removed.includes(patch.slot) || (mask !== undefined && mask & bit[patch.column])) pending.delete(key);
    }
  });
}

function wire(store: LiveStore, slot: number, column: ColumnName): unknown {
  switch (column) {
    case "status":
      return store.statusOf(slot);
    case "label":
      return store.label[slot];
    case "priority":
      return store.priority[slot];
    default:
      return undefined;
  }
}

function patch(store: LiveStore, hash: string, column: ColumnName, value: unknown): Patch | null {
  const slot = store.slotOf(hash);
  if (slot === undefined) return null;
  const before = wire(store, slot, column);
  if (before === value) return null;
  const key = `${hash}/${column}`;
  const entry: Patch = { slot, hash, column, before: pending.get(key)?.before ?? before };
  pending.set(key, entry);
  patching = true;
  try {
    store.local(slot, column, value);
  } finally {
    patching = false;
  }
  return entry;
}

function revert(store: LiveStore, patches: Patch[]) {
  patching = true;
  try {
    for (const p of patches) {
      const key = `${p.hash}/${p.column}`;
      if (pending.get(key) !== p) continue;
      pending.delete(key);
      if (store.slotOf(p.hash) === p.slot) store.local(p.slot, p.column, p.before);
    }
  } finally {
    patching = false;
  }
}

/** The status a row should show right after an action, or null to wait for the server. */
export function expectedStatus(action: Action, status: Status, complete: boolean): Status | null {
  switch (action) {
    case "start":
    case "force_start":
      return status === "Downloading" || status === "Seeding" ? null : complete ? "Seeding" : "Downloading";
    case "pause":
      return "Paused";
    case "stop":
      return complete ? "Completed" : "Paused";
    case "recheck":
      return "Checking";
    default:
      return null;
  }
}

function optimistic(store: LiveStore, action: Action, hashes: string[], extra: Partial<ActionRequest>): Patch[] {
  watch(store);
  const out: Patch[] = [];
  for (const hash of hashes) {
    const slot = store.slotOf(hash);
    if (slot === undefined) continue;
    let p: Patch | null = null;
    if (action === "set_label" && extra.label !== undefined) {
      // Only labels the store already knows: new ones need the server's dictionary.
      const index = store.dict.labels.indexOf(extra.label);
      if (index >= 0) p = patch(store, hash, "label", index);
    } else if (action === "set_priority" && extra.priority !== undefined) {
      p = patch(store, hash, "priority", extra.priority);
    } else {
      const complete = store.size[slot] > 0 && store.completed[slot] >= store.size[slot];
      const next = expectedStatus(action, store.statusOf(slot), complete);
      if (next) p = patch(store, hash, "status", next);
    }
    if (p) out.push(p);
  }
  return out;
}

/** The drag type for rows dragged out of the table; the data is the count. */
export const selectionDrag = "application/x-rstorrent-selection";

/** Whether the daemon accepts changes right now. */
export function actionsAvailable(): boolean {
  return live.server() === "open" && live.global()?.connected !== false;
}

/** Whether the server can reach torrent data (download roots are configured). */
export function filesAvailable(): boolean {
  return (live.hello()?.roots.length ?? 0) > 0;
}

export const noFilesReason = "The server can't see the downloaded files: set download_roots in its config to move or delete data.";

function hashesOf(targets: Targets): string[] {
  return "hashes" in targets && targets.hashes ? targets.hashes : selection.selectedHashes();
}

export async function act(action: Action, extra: Omit<Partial<ActionRequest>, "action" | "hashes" | "selector"> = {}, targets: Targets | null = selection.targets()) {
  if (!targets) return;
  const store = live.store;
  const patches = optimistic(store, action, hashesOf(targets), extra);
  const timer = patches.length ? setTimeout(() => revert(store, patches), confirmWithin) : undefined;
  try {
    const result = await api<BatchResult>("torrents/actions", { method: "POST", body: { ...targets, ...extra, action } });
    if (result.failed.length) {
      const failed = new Set(result.failed.map((f) => f.hash.toUpperCase()));
      revert(store, patches.filter((p) => failed.has(p.hash)));
    }
    report(action, result);
  } catch (error) {
    clearTimeout(timer);
    revert(store, patches);
    toast("error", error instanceof ApiError ? error.message : "The server can't be reached.");
  }
}

export function report(action: Action | "remove" | "move", result: BatchResult) {
  if (result.failed.length) {
    const first = result.failed[0].fault;
    const more = result.failed.length > 1 ? ` (and ${result.failed.length - 1} more)` : "";
    toast("error", `${result.failed.length} failed: ${first}${more}`);
  }
  const verb = action === "remove" ? "Removed" : action === "move" ? "Moving" : (verbs[action] ?? "Updated");
  if (result.ok.length > 1 || (result.ok.length === 1 && (action === "reannounce" || action === "remove"))) {
    toast("info", `${verb} ${result.ok.length} torrent${result.ok.length === 1 ? "" : "s"}`);
  }
}

/** Priority up or down for each selected torrent, from its own priority. */
export async function bumpPriority(step: 1 | -1) {
  const store = live.store;
  const groups = new Map<number, string[]>();
  for (const hash of selection.selectedHashes()) {
    const slot = store.slotOf(hash);
    if (slot === undefined) continue;
    const next = Math.max(0, Math.min(3, store.priority[slot] + step));
    if (next === store.priority[slot]) continue;
    groups.set(next, [...(groups.get(next) ?? []), hash]);
  }
  await Promise.all([...groups].map(([priority, hashes]) => act("set_priority", { priority }, { hashes: hashes as [string, ...string[]] })));
}

export async function copyMagnet(hash: string) {
  try {
    const { uri } = await api<Magnet>(`torrents/${hash}/magnet`);
    await navigator.clipboard.writeText(uri);
    toast("info", "Magnet link copied");
  } catch (error) {
    toast("error", error instanceof ApiError ? error.message : "Couldn't copy the magnet link.");
  }
}

/** Selected torrents that are downloading now, for the recheck warning. */
export function downloadingCount(): number {
  const store = live.store;
  let n = 0;
  for (const hash of selection.selectedHashes()) {
    const slot = store.slotOf(hash);
    if (slot === undefined) continue;
    const status = store.statusOf(slot);
    if (status === "Downloading" || status === "Stalled" || status === "Fetching metadata") n++;
  }
  return n;
}

/** Force recheck, confirming first when it would interrupt downloads (E19.2). */
export function requestRecheck() {
  const targets = selection.targets();
  if (!targets) return;
  const downloading = downloadingCount();
  if (downloading > 0) openDialog({ kind: "recheck", targets, downloading });
  else void act("recheck", {}, targets);
}

/** Del and ⇧Del: Remove asks unless told not to; Remove + data always asks (E19.6). */
export function requestRemove(withData: boolean) {
  if (selection.isEmpty() || !actionsAvailable()) return;
  if (!withData && currentPrefs().confirmRemove === false) void removeSelection(false);
  else openDialog({ kind: "remove", withData });
}

export async function removeSelection(withData: boolean): Promise<boolean> {
  const targets = selection.targets();
  if (!targets) return false;
  const next = rowAfterRemoval();
  try {
    const result = await api<BatchResult>("torrents/remove", { method: "POST", body: { ...targets, withData } });
    report("remove", result);
    if (result.ok.length) {
      if (next) selection.click(next);
      else selection.clear();
    }
    return true;
  } catch (error) {
    toast("error", error instanceof ApiError ? error.message : "The server can't be reached.");
    return false;
  }
}

/** Starts moving torrents to a folder; progress arrives as events (E19.4). False only when the server didn't answer. */
export async function moveTo(targets: Targets, directory: string, moveData: boolean): Promise<boolean> {
  try {
    const result = await api<BatchResult>("torrents/move", { method: "POST", body: { ...targets, directory, moveData } });
    report("move", result);
    return true;
  } catch (error) {
    toast("error", error instanceof ApiError ? error.message : "The server can't be reached.");
    return false;
  }
}

/** Info events worth a toast: a move's progress (failures are warnings or errors already). */
export function toastworthy(message: string): boolean {
  return /^(Moving to |Copying data: |Moved to )/.test(message);
}
