// Torrent actions on the current selection, through /api/v1/torrents/actions.
import { toast } from "../components/Toast";
import { api, ApiError } from "./api";
import type { ActionRequest, BatchResult, Magnet, Targets } from "./live/protocol";
import { live, selection } from "./app";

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
};

/** Whether the daemon accepts changes right now. */
export function actionsAvailable(): boolean {
  return live.server() === "open" && live.global()?.connected !== false;
}

export async function act(action: Action, extra: Omit<Partial<ActionRequest>, "action" | "hashes" | "selector"> = {}, targets: Targets | null = selection.targets()) {
  if (!targets) return;
  try {
    const result = await api<BatchResult>("torrents/actions", { method: "POST", body: { ...targets, ...extra, action } });
    report(action, result);
  } catch (error) {
    toast("error", error instanceof ApiError ? error.message : "The server can't be reached.");
  }
}

function report(action: Action, result: BatchResult) {
  if (result.failed.length) {
    const first = result.failed[0].fault;
    const more = result.failed.length > 1 ? ` (and ${result.failed.length - 1} more)` : "";
    toast("error", `${result.failed.length} failed: ${first}${more}`);
  }
  if (result.ok.length && result.ok.length > 1) toast("info", `${verbs[action] ?? "Updated"} ${result.ok.length} torrents`);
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
  for (const [priority, hashes] of groups) {
    await act("set_priority", { priority }, { hashes: hashes as [string, ...string[]] });
  }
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
