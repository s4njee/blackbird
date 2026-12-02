// Sidebar counts (E18.1–E18.4) in one pass over the store. Faceted, each
// group counts the rows that pass every other group's filter and the
// search, so the numbers say what clicking an item would show.
import type { Filter } from "../live/protocol";
import { statuses, type LiveStore } from "../live/store";
import { compileParts, groupOf, type BaseGroup, type StatusGroup } from "./filter";

/** Above this many torrents the sidebar offers to switch faceting off. */
export const facetedLimit = 20_000;

export interface Facets {
  status: Record<StatusGroup, number>;
  /** By label; "" counts unlabeled torrents. */
  labels: Map<string, number>;
  /** By registrable tracker domain; "" counts torrents with no tracker. */
  trackers: Map<string, number>;
  /** By tag; a torrent counts once under each of its tags. "" counts untagged torrents. */
  tags: Map<string, number>;
  /** Torrents the tags group would show with no tag chosen. */
  tagTotal: number;
  /** Torrents whose every tracker is failing. */
  failing: number;
}

const groupNames: BaseGroup[] = ["downloading", "seeding", "stopped", "checking", "errored"];
/** Each store status number's base group index, so the loop needn't look statuses up by name. */
const groupByStatus = Uint8Array.from(statuses, (status) => groupNames.indexOf(groupOf(status)));
const queuedStatus = statuses.indexOf("Queued");
const stalledStatus = statuses.indexOf("Stalled");

function tally(counts: Int32Array, dict: readonly string[]): Map<string, number> {
  const out = new Map<string, number>();
  for (let i = 0; i < counts.length; i++) {
    if (counts[i] === 0) continue;
    const key = dict[i] ?? "";
    out.set(key, (out.get(key) ?? 0) + counts[i]);
  }
  return out;
}

export function countFacets(store: LiveStore, filter: Filter, faceted: boolean): Facets {
  const p = faceted ? compileParts(filter) : { status: null, label: null, tracker: null, tag: null, search: null };
  const byGroup = new Int32Array(groupNames.length);
  // Dictionary indices count first; names come once at the end.
  const byLabel = new Int32Array(store.dict.labels.length + 1);
  const byTracker = new Int32Array(store.dict.trackers.length + 1);
  // Tag lists count by dictionary index, then each list's count goes to every tag in it.
  const byTagList = new Int32Array(store.dict.tags.length + 1);
  let failing = 0;
  let all = 0;
  // The overlapping groups (docs/spec/status.md), counted in the same pass.
  let completed = 0;
  let active = 0;
  let queued = 0;
  let stalled = 0;
  const { slotId, status, label, tracker, size, down, up, tags } = store;
  const done = store.completed;
  for (let slot = 0; slot < store.capacity; slot++) {
    if (slotId[slot] < 0) continue;
    if (p.search && !p.search(store, slot)) continue;
    const s = !p.status || p.status(store, slot);
    const l = !p.label || p.label(store, slot);
    const t = !p.tracker || p.tracker(store, slot);
    const g = !p.tag || p.tag(store, slot);
    if (s && l && t) byTagList[Math.min(tags[slot], byTagList.length - 1)]++;
    if (!g) continue;
    if (l && t) {
      all++;
      const st = status[slot];
      byGroup[groupByStatus[st]]++;
      if (st === queuedStatus) queued++;
      else if (st === stalledStatus) stalled++;
      if (size[slot] > 0 && done[slot] >= size[slot]) completed++;
      if (down[slot] > 0 || up[slot] > 0) active++;
    }
    if (s && t) byLabel[Math.min(label[slot], byLabel.length - 1)]++;
    if (s && l) {
      byTracker[Math.min(tracker[slot], byTracker.length - 1)]++;
      if (store.failing[slot] === 1) failing++;
    }
  }
  const counts = { all, completed, active, inactive: all - active, queued, stalled } as Record<StatusGroup, number>;
  groupNames.forEach((g, i) => (counts[g] = byGroup[i]));
  let tagTotal = 0;
  const tagCounts = new Map<string, number>();
  for (let i = 0; i < byTagList.length; i++) {
    if (byTagList[i] === 0) continue;
    tagTotal += byTagList[i];
    const text = store.dict.tags[i] ?? "";
    for (const tag of text ? text.split(",") : [""]) tagCounts.set(tag, (tagCounts.get(tag) ?? 0) + byTagList[i]);
  }
  return { status: counts, labels: tally(byLabel, store.dict.labels), trackers: tally(byTracker, store.dict.trackers), tags: tagCounts, tagTotal, failing };
}

/** Labels for the sidebar: named ones alphabetically, then "unlabeled" if any. */
export function labelEntries(facets: Facets, active?: string): [string, number][] {
  const named = [...facets.labels].filter(([label]) => label !== "").sort(([a], [b]) => a.localeCompare(b));
  const none = facets.labels.get("") ?? 0;
  // The active item stays listed even when other filters leave it empty.
  if (active !== undefined && !facets.labels.has(active)) {
    if (active === "") return [...named, ["", 0]];
    named.push([active, 0]);
    named.sort(([a], [b]) => a.localeCompare(b));
  }
  return none > 0 || active === "" ? [...named, ["", none]] : named;
}

/** Trackers for the sidebar, most torrents first. */
export function trackerEntries(facets: Facets, active?: string): [string, number][] {
  const list = [...facets.trackers].filter(([host]) => host !== "");
  if (active !== undefined && active !== "" && !facets.trackers.has(active)) list.push([active, 0]);
  return list.sort(([a, x], [b, y]) => y - x || a.localeCompare(b));
}

/** Tags for the sidebar, alphabetically (case-insensitive); the active one stays listed. */
export function tagEntries(facets: Facets, active?: string): [string, number][] {
  const list = [...facets.tags].filter(([tag]) => tag !== "");
  if (active !== undefined && !facets.tags.has(active)) list.push([active, 0]);
  return list.sort(([a], [b]) => a.toLowerCase().localeCompare(b.toLowerCase()) || a.localeCompare(b));
}
