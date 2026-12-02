// The browser side of the console's filter. It matches the server's
// selector filter (internal/api/targets.go) so "all shown" means the same
// rows to both.
import type { Filter, Status } from "../live/protocol";
import type { ColumnName, LiveStore } from "../live/store";
import { searchTerms } from "./search";

export type StatusGroup = NonNullable<Filter["status"]>;
/** The five groups every torrent belongs to exactly one of, by status. */
export type BaseGroup = "downloading" | "seeding" | "stopped" | "checking" | "errored";

/** Base groups and the canonical statuses in each (plan §4.5). */
export const baseGroups: Record<BaseGroup, readonly Status[]> = {
  downloading: ["Downloading", "Stalled", "Fetching metadata"],
  seeding: ["Seeding"],
  stopped: ["Paused", "Completed", "Queued"],
  checking: ["Checking"],
  errored: ["Errored"],
};

export function groupOf(status: Status): BaseGroup {
  for (const [group, list] of Object.entries(baseGroups)) {
    if (list.includes(status)) return group as BaseGroup;
  }
  return "stopped";
}

export type Predicate = (store: LiveStore, slot: number) => boolean;

const byStatus = (list: readonly Status[]): Predicate => {
  const set = new Set(list);
  return (s, slot) => set.has(s.statusOf(slot));
};

/**
 * Every sidebar status group (docs/spec/status.md). Beyond the base five
 * they overlap: a seeding torrent is also Completed and Active or Inactive.
 * The server's selectors use the same definitions (internal/api/targets.go).
 */
export const statusTests: Record<Exclude<StatusGroup, "all">, Predicate> = {
  downloading: byStatus(baseGroups.downloading),
  seeding: byStatus(baseGroups.seeding),
  stopped: byStatus(baseGroups.stopped),
  checking: byStatus(baseGroups.checking),
  errored: byStatus(baseGroups.errored),
  completed: (s, slot) => s.size[slot] > 0 && s.completed[slot] >= s.size[slot],
  active: (s, slot) => s.down[slot] > 0 || s.up[slot] > 0,
  inactive: (s, slot) => s.down[slot] === 0 && s.up[slot] === 0,
  queued: byStatus(["Queued"]),
  stalled: byStatus(["Stalled"]),
};

export const isStatusGroup = (value: string): value is Exclude<StatusGroup, "all"> => value in statusTests;

/** A filter split by sidebar group, so counts can leave one group out (E18.4). */
export interface FilterParts {
  status: Predicate | null;
  label: Predicate | null;
  /** The trackers group: a tracker host or "All trackers failing". */
  tracker: Predicate | null;
  /** The tags group: torrents with one tag (E29.3). */
  tag: Predicate | null;
  search: Predicate | null;
}

export function all(tests: Predicate[]): Predicate | null {
  if (tests.length === 0) return null;
  if (tests.length === 1) return tests[0];
  return (s, slot) => {
    for (const test of tests) if (!test(s, slot)) return false;
    return true;
  };
}

export function compileParts(filter: Filter): FilterParts {
  let status: Predicate | null = null;
  if (filter.status && filter.status !== "all") status = statusTests[filter.status];
  let label: Predicate | null = null;
  if (filter.label !== undefined) {
    const wanted = filter.label;
    label = (s, slot) => s.labelOf(slot) === wanted;
  }
  const trackers: Predicate[] = [];
  if (filter.failing) trackers.push((s, slot) => s.failing[slot] === 1);
  if (filter.tracker !== undefined) {
    const tracker = filter.tracker;
    trackers.push((s, slot) => s.trackerOf(slot) === tracker);
  }
  let tag: Predicate | null = null;
  if (filter.tag !== undefined) {
    const wanted = filter.tag;
    tag = (s, slot) => s.tagsOf(slot).includes(wanted);
  }
  return { status, label, tracker: all(trackers), tag, search: all(searchTerms(filter.search ?? "")) };
}

/** Compiles a filter. Search terms all match: name substrings, or label:, tracker:, path:, hash:, status:. */
export function compile(filter: Filter): Predicate {
  const p = compileParts(filter);
  return all([p.status, p.label, p.tracker, p.tag, p.search].filter((t): t is Predicate => t !== null)) ?? (() => true);
}

/** Columns whose changes can change whether a row matches, whatever the filter. */
export const filterColumns = ["name", "status", "label", "tracker", "directory", "hash", "failing", "tags"] as const;

/** Columns a filter reads: rates only matter while Active or Inactive is chosen, so rate-only updates stay free otherwise. */
export function filterColumnsFor(filter: Filter): readonly ColumnName[] {
  switch (filter.status) {
    case "active":
    case "inactive":
      return [...filterColumns, "down", "up"];
    case "completed":
      return [...filterColumns, "size", "completed"];
    default:
      return filterColumns;
  }
}

export function isEmpty(filter: Filter): boolean {
  return (!filter.status || filter.status === "all") && filter.label === undefined && filter.tracker === undefined && filter.tag === undefined && !filter.failing && !filter.search?.trim();
}
