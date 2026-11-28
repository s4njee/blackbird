// The browser side of the console's filter. It matches the server's
// selector filter (internal/api/targets.go) so "all shown" means the same
// rows to both.
import type { Filter, Status } from "../live/protocol";
import type { LiveStore } from "../live/store";
import { searchTerms } from "./search";

export type StatusGroup = NonNullable<Filter["status"]>;

/** Sidebar status groups and the canonical statuses in each (plan §4.5). */
export const statusGroups: Record<Exclude<StatusGroup, "all">, readonly Status[]> = {
  downloading: ["Downloading", "Stalled", "Fetching metadata"],
  seeding: ["Seeding"],
  stopped: ["Paused", "Completed", "Queued"],
  checking: ["Checking"],
  errored: ["Errored"],
};

export function groupOf(status: Status): Exclude<StatusGroup, "all"> {
  for (const [group, list] of Object.entries(statusGroups)) {
    if (list.includes(status)) return group as Exclude<StatusGroup, "all">;
  }
  return "stopped";
}

export type Predicate = (store: LiveStore, slot: number) => boolean;

/** A filter split by sidebar group, so counts can leave one group out (E18.4). */
export interface FilterParts {
  status: Predicate | null;
  label: Predicate | null;
  /** The trackers group: a tracker host or "All trackers failing". */
  tracker: Predicate | null;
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
  if (filter.status && filter.status !== "all") {
    const group = new Set(statusGroups[filter.status]);
    status = (s, slot) => group.has(s.statusOf(slot));
  }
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
  return { status, label, tracker: all(trackers), search: all(searchTerms(filter.search ?? "")) };
}

/** Compiles a filter. Search terms all match: name substrings, or label:, tracker:, path:, hash:, status:. */
export function compile(filter: Filter): Predicate {
  const p = compileParts(filter);
  return all([p.status, p.label, p.tracker, p.search].filter((t): t is Predicate => t !== null)) ?? (() => true);
}

/** Columns whose changes can change whether a row matches. */
export const filterColumns = ["name", "status", "label", "tracker", "directory", "hash", "failing"] as const;

export function isEmpty(filter: Filter): boolean {
  return (!filter.status || filter.status === "all") && filter.label === undefined && filter.tracker === undefined && !filter.failing && !filter.search?.trim();
}
