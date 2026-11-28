// Per-user console preferences, kept on the server (/api/v1/prefs) and
// saved shortly after each change.
import { createSignal } from "solid-js";
import { api, apiUrl, session } from "./api";
import type { Preferences } from "./live/protocol";

const [prefs, setPrefs] = createSignal<Preferences>({}, { ownedWrite: true });
export { prefs };

let pending: Preferences = {};
let timer: ReturnType<typeof setTimeout> | undefined;
let current: Preferences = {};
let writes = Promise.resolve();

function patchPrefs(body: Preferences) {
  const request = writes.then(() => api<Preferences>("prefs", { method: "PATCH", body }));
  writes = request.then(() => undefined, () => undefined);
  return request;
}

/** Save a settings edit and wait for the server to confirm it. */
export async function commitPrefs(change: Preferences) {
  clearTimeout(timer);
  const body = { ...pending, ...change };
  pending = {};
  await patchPrefs(body);
  current = { ...current, ...change, ...pending };
  setPrefs(current);
}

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
    void patchPrefs(body).catch(() => undefined);
  }, 500);
}

// A change still waiting when the page goes away is sent on the way out.
if (typeof window !== "undefined") {
  window.addEventListener("pagehide", () => {
    if (!Object.keys(pending).length) return;
    clearTimeout(timer);
    const body = JSON.stringify(pending);
    pending = {};
    const token = session()?.csrfToken;
    void fetch(apiUrl("prefs"), {
      method: "PATCH",
      keepalive: true,
      credentials: "same-origin",
      headers: { "Content-Type": "application/json", ...(token ? { "X-CSRF-Token": token } : {}) },
      body,
    }).catch(() => undefined);
  });
}

/** The latest preferences, including changes not yet flushed to signals. */
export function currentPrefs(): Preferences {
  return current;
}
