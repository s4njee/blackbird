import type { Event } from "./live/protocol";
import { currentPrefs } from "./prefs";

export function notifyTorrent(event: Event, body: string) {
  if (!currentPrefs().notifications || typeof Notification === "undefined" ||
      Notification.permission !== "granted" || !event.hash) return;
  const completed = event.level === "info" && event.message === "Download finished";
  if (!completed && event.level !== "error") return;
  try {
    new Notification(completed ? "Torrent completed" : "Torrent error", { body, tag: `blackbird-${event.hash}` });
  } catch {
    // Some browsers expose Notification but require a service worker.
  }
}
