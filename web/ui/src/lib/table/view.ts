// The table's rows: the store filtered and sorted into an array of slots.
// After the first build, a delta only moves the rows whose sort or filter
// columns changed: they are taken out, sorted among themselves and merged
// back in one pass, so a rates-only update costs nothing (E17.4).
import { limitFraction, seedingSeconds } from "../limits";
import { createSignal, type Accessor, type Setter } from "solid-js";
import type { Filter } from "../live/protocol";
import { bit, type ColumnName, type LiveStore, type StoreEvent } from "../live/store";
import type { ColumnId } from "./columns";
import { compile, filterColumnsFor, type Predicate } from "./filter";

export interface Sort {
  column: ColumnId;
  descending: boolean;
}

export const defaultSort: Sort = { column: "added", descending: true };

/** Status sort order (E17.4), indexed by the store's status numbers. */
const statusRank: Record<string, number> = {
  Errored: 0, Downloading: 1, "Fetching metadata": 2, Stalled: 3, Checking: 4, Seeding: 5, Queued: 6, Paused: 7, Completed: 8,
};

type Key = (store: LiveStore, slot: number) => number | string;

const fraction = (s: LiveStore, slot: number) => (s.size[slot] > 0 ? s.completed[slot] / s.size[slot] : 0);
// Unknown values sort last in either direction.
const last = (n: number) => (Number.isNaN(n) ? Infinity : n);

const keys: Record<ColumnId, Key> = {
  name: (s, slot) => s.nameLower[slot],
  size: (s, slot) => s.size[slot],
  done: fraction,
  status: (s, slot) => statusRank[s.statusOf(slot)] ?? 9,
  swarm: (s, slot) => s.seeds[slot] * 1e6 + s.peers[slot],
  down: (s, slot) => s.down[slot],
  up: (s, slot) => s.up[slot],
  eta: (s, slot) => last(s.eta[slot]),
  ratio: (s, slot) => s.ratio[slot],
  label: (s, slot) => s.labelOf(slot).toLowerCase(),
  added: (s, slot) => s.added[slot],
  tracker: (s, slot) => s.trackerOf(slot).toLowerCase(),
  downloaded: (s, slot) => s.completed[slot],
  uploaded: (s, slot) => s.uploaded[slot],
  remaining: (s, slot) => s.size[slot] - s.completed[slot],
  directory: (s, slot) => s.directoryOf(slot),
  finished: (s, slot) => s.finished[slot],
  hash: (s, slot) => s.hash[slot],
  queue: (s, slot) => last(s.queue[slot]),
  priority: (s, slot) => s.priority[slot],
  // Untagged sorts last ascending, like an empty string after letters would not.
  tags: (s, slot) => (s.dict.tags[s.tags[slot]] || "\uffff").toLowerCase(),
  // Incomplete torrents (no seeding time, no limit progress) sort last.
  seeding: (s, slot) => {
    const seconds = seedingSeconds(s, slot);
    return seconds < 0 ? Infinity : seconds;
  },
  limit: (s, slot) => {
    const fraction = limitFraction(s, slot);
    return Number.isNaN(fraction) ? Infinity : fraction;
  },
};

/** Store columns each sort column reads. */
const sortSources: Record<ColumnId, ColumnName[]> = {
  name: ["name"], size: ["size"], done: ["size", "completed"], status: ["status"], swarm: ["seeds", "peers"],
  down: ["down"], up: ["up"], eta: ["eta"], ratio: ["ratio"], label: ["label"], added: ["added"],
  tracker: ["tracker"], downloaded: ["completed"], uploaded: ["uploaded"], remaining: ["size", "completed"],
  directory: ["directory"], finished: ["finished"], hash: ["hash"], queue: ["queue"], priority: ["priority"], tags: ["tags"],
  seeding: ["size", "completed", "finished"], limit: ["size", "completed", "uploaded", "finished", "label"],
};

export function comparator(store: LiveStore, sort: Sort): (a: number, b: number) => number {
  const key = keys[sort.column];
  const sign = sort.descending ? -1 : 1;
  return (a, b) => {
    const ka = key(store, a);
    const kb = key(store, b);
    if (ka !== kb) {
      // Infinity (unknown) stays last whichever way the column sorts.
      if (ka === Infinity) return 1;
      if (kb === Infinity) return -1;
      return (ka < kb ? -1 : 1) * sign;
    }
    // Ties break on name, then hash, always ascending.
    const na = store.nameLower[a];
    const nb = store.nameLower[b];
    if (na !== nb) return na < nb ? -1 : 1;
    return store.hash[a] < store.hash[b] ? -1 : store.hash[a] > store.hash[b] ? 1 : 0;
  };
}

export class TorrentView {
  /** Slots in display order; only the first `length` entries count. */
  order = new Int32Array(0);
  length = 0;
  readonly version: Accessor<number>;
  readonly filter: Accessor<Filter>;
  readonly sort: Accessor<Sort>;
  private setVersion: Setter<number>;
  private setFilterSignal: Setter<Filter>;
  private setSortSignal: Setter<Sort>;
  private current: { filter: Filter; sort: Sort };
  private predicate: Predicate;
  private compare: (a: number, b: number) => number;
  private relevant = 0;
  private unsubscribe: () => void;

  constructor(
    readonly store: LiveStore,
    filter: Filter = {},
    sort: Sort = defaultSort,
  ) {
    [this.version, this.setVersion] = createSignal(0, { ownedWrite: true });
    [this.filter, this.setFilterSignal] = createSignal<Filter>(filter, { ownedWrite: true });
    [this.sort, this.setSortSignal] = createSignal<Sort>(sort, { ownedWrite: true });
    this.current = { filter, sort };
    this.predicate = compile(filter);
    this.compare = comparator(store, sort);
    this.updateRelevant();
    this.unsubscribe = store.subscribe((event) => this.apply(event));
    this.rebuild();
  }

  dispose() {
    this.unsubscribe();
  }

  /** The filter and sort in effect now (signals lag until a flush). */
  get state() {
    return this.current;
  }

  matches(slot: number): boolean {
    return this.store.slotId[slot] >= 0 && this.predicate(this.store, slot);
  }

  setFilter(filter: Filter) {
    this.current = { ...this.current, filter };
    this.predicate = compile(filter);
    this.updateRelevant();
    this.setFilterSignal(filter);
    this.rebuild();
  }

  setSort(sort: Sort) {
    this.current = { ...this.current, sort };
    this.compare = comparator(this.store, sort);
    this.updateRelevant();
    this.setSortSignal(sort);
    this.rebuild();
  }

  /** Index of a slot in the order, or -1. */
  indexOf(slot: number): number {
    for (let i = 0; i < this.length; i++) if (this.order[i] === slot) return i;
    return -1;
  }

  private updateRelevant() {
    let mask = bit.name | bit.hash; // tie-breakers
    for (const column of sortSources[this.current.sort.column]) mask |= bit[column];
    for (const column of filterColumnsFor(this.current.filter)) mask |= bit[column];
    this.relevant = mask;
  }

  private bump() {
    this.setVersion((v) => v + 1);
  }

  private ensure(capacity: number) {
    if (this.order.length < capacity) {
      const next = new Int32Array(Math.max(capacity, this.order.length * 2, 64));
      next.set(this.order.subarray(0, this.length));
      this.order = next;
    }
  }

  /** Filter and sort everything. */
  rebuild() {
    const matching: number[] = [];
    for (const slot of this.store.slots()) if (this.predicate(this.store, slot)) matching.push(slot);
    matching.sort(this.compare);
    this.ensure(matching.length);
    this.order.set(matching);
    this.length = matching.length;
    this.bump();
  }

  private apply(event: StoreEvent) {
    if (event.type === "reset") {
      this.rebuild();
      return;
    }
    const affected = new Set<number>([...event.added, ...event.removed]);
    for (const [slot, mask] of event.changed) if (mask & this.relevant) affected.add(slot);
    if (affected.size === 0) return;

    // Take the affected rows out, sort the ones that still match, and merge.
    const moved = [...affected].filter((slot) => this.matches(slot)).sort(this.compare);
    const kept = new Int32Array(this.length);
    let k = 0;
    for (let i = 0; i < this.length; i++) {
      const slot = this.order[i];
      if (!affected.has(slot)) kept[k++] = slot;
    }
    this.ensure(k + moved.length);
    let i = 0;
    let j = 0;
    let out = 0;
    while (i < k || j < moved.length) {
      if (j >= moved.length || (i < k && this.compare(kept[i], moved[j]) <= 0)) this.order[out++] = kept[i++];
      else this.order[out++] = moved[j++];
    }
    this.length = out;
    this.bump();
  }
}
