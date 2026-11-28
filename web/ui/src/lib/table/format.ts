// Every value the console shows is formatted here, once (E17.3). Sizes and
// rates use binary units with IEC names (KiB, MiB/s), like the desktop.
import type { ChipTone } from "../../components/Field";
import type { Status } from "../live/protocol";

const units = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];

/** Three significant digits: 3.74 GiB, 44.8 GiB, 212 GiB, 980 B. */
export function bytes(n: number): string {
  if (!Number.isFinite(n) || n < 0) return "—";
  let unit = 0;
  while (n >= 1024 && unit < units.length - 1) {
    n /= 1024;
    unit++;
  }
  if (unit === 0) return `${Math.round(n)} B`;
  const digits = n >= 100 ? 0 : n >= 10 ? 1 : 2;
  // 1023.6 rounds to "1024" at zero digits; carry to the next unit.
  if (Number(n.toFixed(digits)) >= 1024 && unit < units.length - 1) return `1.00 ${units[unit + 1]}`;
  return `${n.toFixed(digits)} ${units[unit]}`;
}

/** A rate, or an em dash when idle. */
export function rate(n: number): string {
  return n > 0 ? `${bytes(n)}/s` : "—";
}

const pad = (n: number) => String(n).padStart(2, "0");

/**
 * Time left: "4m 12s", "5h 03m", "2d 04h"; "∞" while downloading without an
 * estimate; "—" otherwise.
 */
export function eta(seconds: number, downloading: boolean): string {
  if (!Number.isFinite(seconds) || seconds < 0) return downloading ? "∞" : "—";
  seconds = Math.round(seconds);
  if (seconds >= 100 * 86400) return "∞";
  if (seconds >= 86400) return `${Math.floor(seconds / 86400)}d ${pad(Math.floor((seconds % 86400) / 3600))}h`;
  if (seconds >= 3600) return `${Math.floor(seconds / 3600)}h ${pad(Math.floor((seconds % 3600) / 60))}m`;
  if (seconds >= 60) return `${Math.floor(seconds / 60)}m ${pad(seconds % 60)}s`;
  return `${seconds}s`;
}

export function ratio(r: number): string {
  return Number.isFinite(r) ? r.toFixed(2) : "—";
}

const months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/** "12:04 today", "Aug 30", or "Aug 30, 2025" in another year; local time. */
export function added(unix: number, now = new Date()): string {
  if (!unix) return "—";
  const d = new Date(unix * 1000);
  if (d.toDateString() === now.toDateString()) return `${pad(d.getHours())}:${pad(d.getMinutes())} today`;
  const day = `${months[d.getMonth()]} ${d.getDate()}`;
  return d.getFullYear() === now.getFullYear() ? day : `${day}, ${d.getFullYear()}`;
}

/** A thousands-separated count, e.g. "1,204". */
export function count(n: number): string {
  return Math.round(n).toLocaleString("en-US");
}

export const downloadingStatuses: ReadonlySet<Status> = new Set(["Downloading", "Stalled", "Fetching metadata"]);
export const stoppedStatuses: ReadonlySet<Status> = new Set(["Paused", "Queued", "Completed"]);

/** The table's status text (plan §4.5). */
export function statusText(status: Status, fraction: number, message: string): string {
  switch (status) {
    case "Paused":
      return "Stopped";
    case "Checking":
      return `Checking ${Math.floor(fraction * 100)}%`;
    case "Errored":
      return /tracker/i.test(message) ? "Tracker error" : "Error";
    default:
      return status;
  }
}

export type StatusTone = "error" | "stopped" | "complete" | "active" | "stalled";

/** Error red, stopped grey, complete/seeding dim, stalled amber-brown, else the accent. */
export function statusTone(status: Status): StatusTone {
  switch (status) {
    case "Errored":
      return "error";
    case "Paused":
    case "Queued":
      return "stopped";
    case "Completed":
    case "Seeding":
      return "complete";
    case "Stalled":
      return "stalled";
    default:
      return "active";
  }
}

/** Seeds / peers: "38 / 112", or "— / 44" once there is nothing left to download. */
export function swarm(seeds: number, peers: number, complete: boolean): string {
  return `${complete ? "—" : count(seeds)} / ${count(peers)}`;
}

const knownLabels: Record<string, ChipTone> = { iso: "accent", archive: "warn", kernel: "up", apps: "apps", media: "error" };
const palette: ChipTone[] = ["accent", "up", "warn", "apps", "error", "neutral"];

/** The design's label colours, and a stable colour for any other label. */
export function labelTone(label: string, colors?: Record<string, ChipTone>): ChipTone {
  if (colors && Object.hasOwn(colors, label)) return colors[label];
  const known = knownLabels[label.toLowerCase()];
  if (known) return known;
  let hash = 0;
  for (let i = 0; i < label.length; i++) hash = (hash * 31 + label.charCodeAt(i)) | 0;
  return palette[Math.abs(hash) % palette.length];
}

const priorities = ["Off", "Low", "Normal", "High"];
export function priority(p: number): string {
  return priorities[p] ?? "Normal";
}
