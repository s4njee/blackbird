// Per-user console preferences, kept on the server (/api/v1/prefs) and
// saved shortly after each change.
import { createSignal } from "solid-js";
import { api } from "./api";
import type { Preferences } from "./live/protocol";

const [prefs, setPrefs] = createSignal<Preferences>({}, { ownedWrite: true });
export { prefs };

let pending: Preferences = {};
let timer: ReturnType<typeof setTimeout> | undefined;
let current: Preferences = {};

export async function loadPrefs(): Promise<Preferences> {
  try {
    current = await api<Preferences>("prefs");
  } catch {
    current = {};
  }
  setPrefs(current);
  return current;
}

/** Merges a change now and sends it to the server half a second later. */
export function savePrefs(change: Preferences) {
  current = { ...current, ...change };
  pending = { ...pending, ...change };
  setPrefs(current);
  clearTimeout(timer);
  timer = setTimeout(() => {
    const body = pending;
    pending = {};
    void api("prefs", { method: "PATCH", body }).catch(() => undefined);
  }, 500);
}

/** The latest preferences, including changes not yet flushed to signals. */
export function currentPrefs(): Preferences {
  return current;
}
