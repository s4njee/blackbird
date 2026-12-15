import { createSignal } from "solid-js";
import { api } from "./api";
import type { DiskSpaceView, DiskSpaceVolume } from "./live/protocol";
import { currentPrefs } from "./prefs";

const [view, setView] = createSignal<DiskSpaceView>();
export const diskSpace = view;
let generation = 0;

export function publishDiskSpace(value: DiskSpaceView) {
  generation++;
  setView(value);
}

export function diskSpaceAmount(volume: DiskSpaceVolume) {
  if (volume.free == null || !volume.total) return "Space could not be checked";
  return `${(volume.free / 1024 ** 3).toFixed(2)} GiB free (${(100 * volume.free / volume.total).toFixed(1)}%)`;
}

export async function refreshDiskSpace(signal: AbortSignal) {
  const id = ++generation;
  const result = await api<DiskSpaceView>("disk-space", { signal });
  if (id !== generation || signal.aborted) return;
  const previous = view();
  setView(result);
  if (!previous?.checked || !currentPrefs().notifications || typeof Notification === "undefined" || Notification.permission !== "granted") return;
  for (const volume of result.volumes) {
    // A reload or a remounted disk still shows the banner, without a fresh
    // system notification until this session has seen that filesystem healthy.
    if (volume.status !== "low" || !previous.volumes.some((old) => old.id === volume.id && old.status === "ok")) continue;
    try {
      new Notification("Low disk space", { body: `${volume.paths[0]} · ${diskSpaceAmount(volume)}`, tag: `blackbird-storage-${volume.id}` });
    } catch {
      // Not all browsers support notifications from a document.
    }
  }
}
