// Share limits in the console (E31.2, docs/spec/share-limits.md): parsing
// and wording for the editors, the server's levels and the torrents with
// limits of their own (for the limit column), and what a torrent inherits.
import { createSignal } from "solid-js";
import { api } from "./api";
import type { LiveStore } from "./live/store";
import type { EffectiveLimit, ShareLimitSettings, ShareLimits, TorrentLimitList } from "./live/protocol";
import * as format from "./table/format";

export type LimitAction = NonNullable<ShareLimits["action"]>;

export const actionLabels: Record<LimitAction, string> = {
  stop: "Stop",
  remove: "Remove (keep data)",
  remove_data: "Remove + data",
};

const maxMinutes = 5_256_000;

/** "90m", "36h", "3d", "1d 12h" or plain minutes → minutes; "none" → -1; "" → undefined (inherit). */
export function parseSpan(text: string): number | undefined | null {
  const t = text.trim().toLowerCase();
  if (!t) return undefined;
  if (t === "none" || t === "no limit" || t === "-1") return -1;
  let total = 0;
  const parts = t.split(/\s+/);
  for (const part of parts) {
    const match = /^(\d+(?:\.\d+)?)([mhdw]?)$/.exec(part);
    if (!match) return null;
    const n = Number(match[1]);
    total += n * { "": 1, m: 1, h: 60, d: 1440, w: 10080 }[match[2] as "" | "m" | "h" | "d" | "w"];
  }
  total = Math.round(total);
  return total >= 1 && total <= maxMinutes ? total : null;
}

/** Minutes as the editors show them: "45m", "5h 03m", "3d 04h"; -1 → "none". */
export function formatSpan(minutes: number): string {
  if (minutes === -1) return "none";
  if (minutes % 1440 === 0) return `${minutes / 1440}d`;
  if (minutes % 60 === 0 && minutes < 1440) return `${minutes / 60}h`;
  return format.eta(minutes * 60, false);
}

/** "2", "1.5", "none" → ratio; "" → undefined (inherit). */
export function parseRatio(text: string): number | undefined | null {
  const t = text.trim().toLowerCase();
  if (!t) return undefined;
  if (t === "none" || t === "no limit" || t === "-1") return -1;
  const n = Number(t);
  return Number.isFinite(n) && n >= 0.01 && n <= 1000 ? Math.round(n * 100) / 100 : null;
}

export function formatRatio(ratio: number): string {
  return ratio === -1 ? "none" : ratio.toFixed(2);
}

/** The text form an editor edits; empty fields inherit. */
export interface LimitDraft {
  ratio: string;
  seeding: string;
  inactive: string;
  action: LimitAction | "";
}

export function draftOf(limits: ShareLimits | undefined): LimitDraft {
  return {
    ratio: limits?.ratio === undefined ? "" : formatRatio(limits.ratio),
    seeding: limits?.seedingMinutes === undefined ? "" : formatSpan(limits.seedingMinutes),
    inactive: limits?.inactiveMinutes === undefined ? "" : formatSpan(limits.inactiveMinutes),
    action: limits?.action ?? "",
  };
}

export interface DraftProblems {
  ratio?: string;
  seeding?: string;
  inactive?: string;
}

/** The limits a draft stands for, or the fields that don't parse. */
export function limitsOf(draft: LimitDraft): { limits: ShareLimits } | { problems: DraftProblems } {
  const ratio = parseRatio(draft.ratio);
  const seeding = parseSpan(draft.seeding);
  const inactive = parseSpan(draft.inactive);
  const problems: DraftProblems = {};
  if (ratio === null) problems.ratio = "Enter a ratio from 0.01 to 1000, or none.";
  if (seeding === null) problems.seeding = "Enter a time such as 90m, 36h or 3d, or none.";
  if (inactive === null) problems.inactive = "Enter a time such as 30m or 2h, or none.";
  if (Object.keys(problems).length) return { problems };
  const limits: ShareLimits = {};
  if (ratio != null) limits.ratio = ratio;
  if (seeding != null) limits.seedingMinutes = seeding;
  if (inactive != null) limits.inactiveMinutes = inactive;
  if (draft.action) limits.action = draft.action;
  return { limits };
}

/** Where a limit comes from, in a sentence. */
export function sourceText(from: string, label?: string): string {
  switch (from) {
    case "torrent":
      return "this torrent";
    case "label":
      return label ? `label “${label}”` : "its label";
    case "rtorrent":
      return "rtorrent's ratio group";
    default:
      return "global";
  }
}

export function limitText(kind: "ratio" | "seeding" | "inactive", limit: EffectiveLimit | undefined, label?: string): string {
  if (!limit) return "none";
  const value = limit.value === -1 ? "none" : kind === "ratio" ? limit.value.toFixed(2) : format.eta(limit.value * 60, false);
  return `${value} (${sourceText(limit.from, label)})`;
}

// --- The server's levels and torrents' own limits, shared by the views.

const [settings, setSettings] = createSignal<ShareLimitSettings | null>(null, { ownedWrite: true });
const [own, setOwn] = createSignal<Record<string, ShareLimits>>({}, { ownedWrite: true });
const [version, setVersion] = createSignal(0, { ownedWrite: true });
export { settings as shareLimitSettings, version as shareLimitsVersion };

let loading: Promise<void> | null = null;
let loadedAt = 0;

/** Loads the levels and the torrents' own limits; again when older than maxAge. */
export function loadShareLimits(maxAge = 60_000): Promise<void> {
  if (loading) return loading;
  if (Date.now() - loadedAt < maxAge) return Promise.resolve();
  loading = Promise.all([api<ShareLimitSettings>("share-limits"), api<TorrentLimitList>("share-limits/torrents")])
    .then(([levels, list]) => {
      setSettings(levels);
      setOwn(list.torrents);
      loadedAt = Date.now();
      setVersion((n) => n + 1);
    })
    .catch(() => undefined)
    .finally(() => (loading = null));
  return loading;
}

/** After a change: load again now. */
export function reloadShareLimits(): Promise<void> {
  loadedAt = 0;
  return loadShareLimits();
}

/** Sets the data directly, as a load would (tests and benchmarks). */
export function setShareLimitData(levels: ShareLimitSettings, torrents: Record<string, ShareLimits>) {
  setSettings(levels);
  setOwn(torrents);
  loadedAt = Date.now();
  setVersion((n) => n + 1);
}

export function ownLimits(hash: string): ShareLimits | undefined {
  return own()[hash.toUpperCase()];
}

/** What a torrent with this label gets from the levels above its own. */
export function inherited(label: string, levels = settings()): { ratio?: EffectiveLimit; seeding?: EffectiveLimit; inactive?: EffectiveLimit; action: { value: LimitAction; from: string } } {
  const fromLabel = label ? levels?.labels[label] : undefined;
  const global = levels?.global;
  const pick = (labelValue: number | undefined, globalValue: number | undefined, globalFrom: EffectiveLimit["from"] = "global"): EffectiveLimit | undefined =>
    labelValue !== undefined ? { value: labelValue, from: "label" } : globalValue !== undefined && globalValue !== -1 ? { value: globalValue, from: globalFrom } : undefined;
  return {
    ratio: pick(fromLabel?.ratio, global?.ratio, "rtorrent"),
    seeding: pick(fromLabel?.seedingMinutes, global?.seedingMinutes),
    inactive: pick(fromLabel?.inactiveMinutes, global?.inactiveMinutes),
    action: fromLabel?.action ? { value: fromLabel.action, from: "label" } : { value: global?.action ?? "stop", from: "global" },
  };
}

export interface LimitProgress {
  /** How far along the nearest limit is, 0 to 1 (or more once reached). */
  fraction: number;
  text: string;
  title: string;
}

// inherited() per label, until the data changes; the table asks for every row.
let cacheFor = -1;
const cache = new Map<string, ReturnType<typeof inherited>>();
function inheritedCached(label: string) {
  if (cacheFor !== version()) {
    cache.clear();
    cacheFor = version();
  }
  let entry = cache.get(label);
  if (!entry) cache.set(label, (entry = inherited(label)));
  return entry;
}

/** How far along the nearest limit a complete torrent is, or NaN; cheap enough to sort by. */
export function limitFraction(store: LiveStore, slot: number, now = Date.now() / 1000): number {
  if (!(store.size[slot] > 0 && store.completed[slot] >= store.size[slot])) return NaN;
  const up = inheritedCached(store.labelOf(slot));
  const mine = own()[store.hash[slot]];
  const ratioLimit = mine?.ratio ?? up.ratio?.value;
  const seedingLimit = mine?.seedingMinutes ?? up.seeding?.value;
  let best = NaN;
  if (ratioLimit !== undefined && ratioLimit > 0) best = (store.completed[slot] > 0 ? store.uploaded[slot] / store.completed[slot] : 0) / ratioLimit;
  const finished = store.finished[slot] || store.added[slot];
  if (seedingLimit !== undefined && seedingLimit > 0 && finished > 0) {
    const fraction = Math.max(0, now - finished) / (seedingLimit * 60);
    if (!(fraction <= best)) best = fraction;
  }
  return best;
}

/** Progress toward the nearest ratio or seeding-time limit, for a complete torrent. */
export function limitProgress(store: LiveStore, slot: number, now = Date.now() / 1000): LimitProgress | null {
  if (!(store.size[slot] > 0 && store.completed[slot] >= store.size[slot])) return null;
  const label = store.labelOf(slot);
  const up = inheritedCached(label);
  const mine = ownLimits(store.hash[slot]);
  const ratioLimit = mine?.ratio !== undefined ? { value: mine.ratio, from: "torrent" } : up.ratio;
  const seedingLimit = mine?.seedingMinutes !== undefined ? { value: mine.seedingMinutes, from: "torrent" } : up.seeding;
  let best: LimitProgress | null = null;
  const consider = (fraction: number, what: string) => {
    if (!best || fraction > best.fraction) best = { fraction, text: `${Math.min(999, Math.floor(fraction * 100))}%`, title: what };
  };
  if (ratioLimit && ratioLimit.value > 0) {
    const ratio = store.completed[slot] > 0 ? store.uploaded[slot] / store.completed[slot] : 0;
    consider(ratio / ratioLimit.value, `Ratio ${ratio.toFixed(2)} of ${ratioLimit.value.toFixed(2)} (${sourceText(ratioLimit.from, label)})`);
  }
  const finished = store.finished[slot] || store.added[slot];
  if (seedingLimit && seedingLimit.value > 0 && finished > 0) {
    const seeded = Math.max(0, now - finished);
    consider(seeded / (seedingLimit.value * 60), `Seeded ${format.eta(seeded, false)} of ${format.eta(seedingLimit.value * 60, false)} (${sourceText(seedingLimit.from, label)})`);
  }
  return best;
}

/** Seconds since a complete torrent finished, or -1. */
export function seedingSeconds(store: LiveStore, slot: number, now = Date.now() / 1000): number {
  if (!(store.size[slot] > 0 && store.completed[slot] >= store.size[slot])) return -1;
  const finished = store.finished[slot] || store.added[slot];
  return finished > 0 ? Math.max(0, now - finished) : -1;
}
