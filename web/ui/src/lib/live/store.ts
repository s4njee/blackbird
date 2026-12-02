// The browser's copy of every torrent (ADR-0007): numeric columns in typed
// arrays indexed by a dense slot, strings interned in the server's
// dictionaries, and one version signal per row so a visible row re-renders
// only when it changed.
import { createSignal, type Accessor, type Setter } from "solid-js";
import type { Delta, Dictionary, DictionaryBase, Hello, Snapshot, Status } from "./protocol";

export const statuses: readonly Status[] = [
  "Checking",
  "Errored",
  "Queued",
  "Paused",
  "Downloading",
  "Stalled",
  "Seeding",
  "Completed",
  "Fetching metadata",
];
const statusIndex = new Map(statuses.map((s, i) => [s, i]));

/** Column ids, in the protocol's fixed order. */
export const columnNames = [
  "hash",
  "name",
  "size",
  "completed",
  "status",
  "seeds",
  "peers",
  "down",
  "up",
  "eta",
  "ratio",
  "label",
  "added",
  "tracker",
  "directory",
  "message",
  "uploaded",
  "finished",
  "queue",
  "priority",
  "failing",
  "tags",
] as const;
export type ColumnName = (typeof columnNames)[number];

/** Bit per column, for change masks. */
export const bit = Object.fromEntries(columnNames.map((name, i) => [name, 1 << i])) as Record<ColumnName, number>;

type Kind = "labels" | "trackers" | "directories" | "messages" | "tags";
const kinds: Kind[] = ["labels", "trackers", "directories", "messages", "tags"];
const dictionaryColumn: Partial<Record<ColumnName, Kind>> = {
  label: "labels",
  tracker: "trackers",
  directory: "directories",
  message: "messages",
};

export type StoreEvent =
  | { type: "reset" }
  | { type: "delta"; added: number[]; removed: number[]; changed: Map<number, number> };

/** Thrown when frames arrive out of order; the caller reconnects for a fresh snapshot. */
export class StreamGap extends Error {}

export class LiveStore {
  capacity = 0;
  /** Number of occupied slots. */
  count = 0;
  epoch = "";
  seq = -1;
  ready = false;

  hash: string[] = [];
  name: string[] = [];
  nameLower: string[] = [];
  size = new Float64Array(0);
  completed = new Float64Array(0);
  down = new Float64Array(0);
  up = new Float64Array(0);
  /** Seconds; NaN when unknown. */
  eta = new Float64Array(0);
  ratio = new Float64Array(0);
  added = new Float64Array(0);
  seeds = new Uint32Array(0);
  peers = new Uint32Array(0);
  status = new Uint8Array(0);
  label = new Uint32Array(0);
  tracker = new Uint32Array(0);
  directory = new Uint32Array(0);
  message = new Uint32Array(0);
  uploaded = new Float64Array(0);
  /** Unix seconds the download completed; 0 if not yet. */
  finished = new Float64Array(0);
  /** Queue position (1 = first); NaN when not queued. */
  queue = new Float64Array(0);
  /** 0 off, 1 low, 2 normal, 3 high. */
  priority = new Uint8Array(0);
  /** 1 when every enabled tracker is failing. */
  failing = new Uint8Array(0);
  /** Index into dict.tags: the torrent's whole tag list (docs/spec/tags.md). */
  tags = new Uint32Array(0);

  dict: Record<Kind, string[]> = { labels: [], trackers: [], directories: [], messages: [], tags: [] };
  /** dict.tags entries split into lists, filled as they are first read. */
  private tagLists: string[][] = [];
  /** Server id of each slot; -1 when free. */
  slotId = new Int32Array(0);
  private idSlot = new Map<number, number>();
  private hashSlot = new Map<string, number>();
  private free: number[] = [];
  private versions: [Accessor<number>, Setter<number>][] = [];
  private columns: number[] = [];
  private listeners = new Set<(event: StoreEvent) => void>();

  /** Bumps whenever the set of rows changes or the store is replaced. */
  readonly rowsVersion: Accessor<number>;
  private setRowsVersion: Setter<number>;

  constructor() {
    [this.rowsVersion, this.setRowsVersion] = createSignal(0);
  }

  subscribe(listener: (event: StoreEvent) => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  private emit(event: StoreEvent) {
    for (const listener of this.listeners) listener(event);
  }

  /** Reading the version in a render effect re-runs it when the row changes. */
  version(slot: number): number {
    return this.versions[slot]?.[0]() ?? 0;
  }

  slotOf(hash: string): number | undefined {
    return this.hashSlot.get(hash);
  }

  slotOfId(id: number): number | undefined {
    return this.idSlot.get(id);
  }

  /** The torrent's tags, sorted; the array is shared, don't change it. */
  tagsOf(slot: number): readonly string[] {
    const index = this.tags[slot];
    let list = this.tagLists[index];
    if (!list) {
      const text = this.dict.tags[index] ?? "";
      list = text ? text.split(",") : [];
      this.tagLists[index] = list;
    }
    return list;
  }
  labelOf(slot: number) {
    return this.dict.labels[this.label[slot]] ?? "";
  }
  trackerOf(slot: number) {
    return this.dict.trackers[this.tracker[slot]] ?? "";
  }
  directoryOf(slot: number) {
    return this.dict.directories[this.directory[slot]] ?? "";
  }
  messageOf(slot: number) {
    return this.dict.messages[this.message[slot]] ?? "";
  }
  statusOf(slot: number): Status {
    return statuses[this.status[slot]];
  }

  /** Occupied slots, in slot order. */
  *slots(): Generator<number> {
    for (let slot = 0; slot < this.capacity; slot++) if (this.slotId[slot] >= 0) yield slot;
  }

  hello(frame: Hello) {
    // Map the server's column order onto ours; unknown columns are ignored.
    this.columns = frame.columns.map((name) => columnNames.indexOf(name as ColumnName));
    if (frame.epoch !== this.epoch) this.ready = false;
  }

  private grow(capacity: number) {
    if (capacity <= this.capacity) return;
    const next = Math.max(capacity, Math.ceil(this.capacity * 1.5), 64);
    const f64 = (a: Float64Array) => {
      const b = new Float64Array(next);
      b.set(a);
      return b;
    };
    const u32 = (a: Uint32Array) => {
      const b = new Uint32Array(next);
      b.set(a);
      return b;
    };
    this.size = f64(this.size);
    this.completed = f64(this.completed);
    this.down = f64(this.down);
    this.up = f64(this.up);
    this.eta = f64(this.eta);
    this.ratio = f64(this.ratio);
    this.added = f64(this.added);
    this.uploaded = f64(this.uploaded);
    this.finished = f64(this.finished);
    this.queue = f64(this.queue);
    this.seeds = u32(this.seeds);
    this.peers = u32(this.peers);
    this.label = u32(this.label);
    this.tags = u32(this.tags);
    this.tracker = u32(this.tracker);
    this.directory = u32(this.directory);
    this.message = u32(this.message);
    const status = new Uint8Array(next);
    status.set(this.status);
    this.status = status;
    const priority = new Uint8Array(next).fill(2);
    priority.set(this.priority);
    this.priority = priority;
    const failing = new Uint8Array(next);
    failing.set(this.failing);
    this.failing = failing;
    const ids = new Int32Array(next).fill(-1);
    ids.set(this.slotId);
    this.slotId = ids;
    for (let slot = this.capacity; slot < next; slot++) {
      this.versions.push(createSignal(0, { ownedWrite: true }));
      this.hash.push("");
      this.name.push("");
      this.nameLower.push("");
    }
    for (let slot = next - 1; slot >= this.capacity; slot--) this.free.push(slot);
    this.capacity = next;
  }

  private set(slot: number, column: number, value: unknown) {
    switch (columnNames[column]) {
      case "hash": {
        const previous = this.hash[slot];
        if (previous && this.hashSlot.get(previous) === slot) this.hashSlot.delete(previous);
        this.hash[slot] = value as string;
        this.hashSlot.set(value as string, slot);
        break;
      }
      case "name":
        this.name[slot] = value as string;
        this.nameLower[slot] = (value as string).toLowerCase();
        break;
      case "size":
        this.size[slot] = value as number;
        break;
      case "completed":
        this.completed[slot] = value as number;
        break;
      case "status":
        this.status[slot] = statusIndex.get(value as Status) ?? 0;
        break;
      case "seeds":
        this.seeds[slot] = (value as number | null) ?? 0;
        break;
      case "peers":
        this.peers[slot] = (value as number | null) ?? 0;
        break;
      case "down":
        this.down[slot] = value as number;
        break;
      case "up":
        this.up[slot] = value as number;
        break;
      case "eta":
        this.eta[slot] = value === null ? NaN : (value as number);
        break;
      case "ratio":
        this.ratio[slot] = value as number;
        break;
      case "label":
        this.label[slot] = value as number;
        break;
      case "added":
        this.added[slot] = value as number;
        break;
      case "tracker":
        this.tracker[slot] = value as number;
        break;
      case "directory":
        this.directory[slot] = value as number;
        break;
      case "message":
        this.message[slot] = value as number;
        break;
      case "uploaded":
        this.uploaded[slot] = value as number;
        break;
      case "finished":
        this.finished[slot] = value as number;
        break;
      case "queue":
        this.queue[slot] = value === null ? NaN : (value as number);
        break;
      case "priority":
        this.priority[slot] = value as number;
        break;
      case "failing":
        this.failing[slot] = value ? 1 : 0;
        break;
      case "tags":
        this.tags[slot] = value as number;
        break;
    }
  }

  private bump(slot: number) {
    const [, setVersion] = this.versions[slot];
    setVersion((v) => v + 1);
  }

  private insert(ids: number[], cols: unknown[][]): number[] {
    this.grow(this.count + ids.length);
    const slots: number[] = [];
    for (let row = 0; row < ids.length; row++) {
      const id = ids[row];
      let slot = this.idSlot.get(id);
      if (slot === undefined) {
        slot = this.free.pop()!;
        this.idSlot.set(id, slot);
        this.slotId[slot] = id;
        this.count++;
      }
      for (let c = 0; c < cols.length; c++) {
        const column = this.columns[c];
        if (column >= 0) this.set(slot, column, cols[c][row]);
      }
      this.bump(slot);
      slots.push(slot);
    }
    return slots;
  }

  private release(id: number): number | undefined {
    const slot = this.idSlot.get(id);
    if (slot === undefined) return undefined; // removing an unknown id does nothing
    this.idSlot.delete(id);
    if (this.hashSlot.get(this.hash[slot]) === slot) this.hashSlot.delete(this.hash[slot]);
    this.slotId[slot] = -1;
    this.hash[slot] = this.name[slot] = this.nameLower[slot] = "";
    this.free.push(slot);
    this.count--;
    this.bump(slot);
    return slot;
  }

  snapshot(frame: Snapshot) {
    this.epoch = frame.epoch;
    this.seq = frame.seq;
    this.idSlot.clear();
    this.hashSlot.clear();
    this.free = [];
    this.count = 0;
    this.slotId.fill(-1);
    for (let slot = this.capacity - 1; slot >= 0; slot--) {
      this.hash[slot] = this.name[slot] = this.nameLower[slot] = "";
      this.free.push(slot);
    }
    for (const kind of kinds) this.dict[kind] = [...(frame.dict[kind] ?? [])];
    this.tagLists = [];
    this.insert(frame.ids, frame.cols as unknown[][]);
    this.ready = true;
    this.setRowsVersion((v) => v + 1);
    this.emit({ type: "reset" });
  }

  private appendDictionary(dict: Dictionary, base: DictionaryBase) {
    for (const kind of kinds) {
      const list = this.dict[kind];
      // A server from before a kind existed sends neither its entries nor its base.
      const from = base[kind] ?? list.length;
      if (from > list.length) throw new StreamGap(`dictionary ${kind} starts at ${from}, have ${list.length}`);
      const additions = dict[kind] ?? [];
      for (let i = list.length - from; i < additions.length; i++) list.push(additions[i]);
    }
  }

  delta(frame: Delta) {
    if (!this.ready) return;
    if (frame.seq !== this.seq + 1) throw new StreamGap(`expected delta ${this.seq + 1}, got ${frame.seq}`);
    this.seq = frame.seq;
    this.appendDictionary(frame.dict, frame.dictBase);
    const removed: number[] = [];
    for (const id of frame.removed) {
      const slot = this.release(id);
      if (slot !== undefined) removed.push(slot);
    }
    const added = this.insert(frame.added.ids, frame.added.cols as unknown[][]);
    const changed = new Map<number, number>();
    for (const run of frame.changed) {
      const slot = this.idSlot.get(run[0] as number);
      if (slot === undefined) continue;
      let mask = changed.get(slot) ?? 0;
      for (let i = 1; i + 1 < run.length; i += 2) {
        const column = this.columns[run[i] as number];
        if (column >= 0) {
          this.set(slot, column, run[i + 1]);
          mask |= 1 << column;
        }
      }
      changed.set(slot, mask);
      this.bump(slot);
    }
    if (added.length || removed.length) this.setRowsVersion((v) => v + 1);
    this.emit({ type: "delta", added, removed, changed });
  }

  /**
   * Applies a change made in this browser before the server confirms it
   * (an optimistic status). The next delta replaces it with the truth.
   */
  local(slot: number, column: ColumnName, value: unknown) {
    if (this.slotId[slot] < 0) return;
    this.set(slot, columnNames.indexOf(column), value);
    this.bump(slot);
    this.emit({ type: "delta", added: [], removed: [], changed: new Map([[slot, bit[column]]]) });
  }

  /** Forget everything until the next snapshot (resync or epoch change). */
  clear() {
    this.ready = false;
  }
}

export function isDictionaryColumn(name: ColumnName): boolean {
  return dictionaryColumn[name] !== undefined;
}
