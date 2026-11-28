// The browser side of the console's filter. It matches the server's
// selector filter (internal/api/targets.go) so "all shown" means the same
// rows to both.
import type { Filter, Status } from "../live/protocol";
import type { LiveStore } from "../live/store";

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

/** Compiles a filter. Search terms all match: name substrings, or label:, tracker:, path:, hash:, status:. */
export function compile(filter: Filter): Predicate {
  const tests: Predicate[] = [];
  if (filter.status && filter.status !== "all") {
    const group = new Set(statusGroups[filter.status]);
    tests.push((s, slot) => group.has(s.statusOf(slot)));
  }
  if (filter.label !== undefined) {
    const label = filter.label;
    tests.push((s, slot) => s.labelOf(slot) === label);
  }
  if (filter.tracker !== undefined) {
    const tracker = filter.tracker;
    tests.push((s, slot) => s.trackerOf(slot) === tracker);
  }
  for (const term of (filter.search ?? "").toLowerCase().split(/\s+/).filter(Boolean)) {
    const colon = term.indexOf(":");
    const prefix = colon > 0 ? term.slice(0, colon) : "";
    const value = colon > 0 ? term.slice(colon + 1) : "";
    switch (value && prefix) {
      case "label":
        tests.push((s, slot) => s.labelOf(slot).toLowerCase().includes(value));
        break;
      case "tracker":
        tests.push((s, slot) => s.trackerOf(slot).toLowerCase().includes(value));
        break;
      case "path":
        tests.push((s, slot) => s.directoryOf(slot).toLowerCase().includes(value));
        break;
      case "hash":
        tests.push((s, slot) => s.hash[slot].toLowerCase().startsWith(value));
        break;
      case "status":
        tests.push((s, slot) => s.statusOf(slot).toLowerCase().includes(value));
        break;
      default:
        tests.push((s, slot) => s.nameLower[slot].includes(term));
    }
  }
  if (tests.length === 0) return () => true;
  if (tests.length === 1) return tests[0];
  return (s, slot) => {
    for (const test of tests) if (!test(s, slot)) return false;
    return true;
  };
}

/** Columns whose changes can change whether a row matches. */
export const filterColumns = ["name", "status", "label", "tracker", "directory", "hash"] as const;

export function isEmpty(filter: Filter): boolean {
  return (!filter.status || filter.status === "all") && filter.label === undefined && filter.tracker === undefined && !filter.search?.trim();
}
