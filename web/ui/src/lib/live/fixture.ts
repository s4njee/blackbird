// Random stores for property tests and benches: every column, in the
// store's own column order, from a seeded generator.
import type { Delta, Hello, Snapshot, Status } from "./protocol";
import { LiveStore, columnNames, statuses } from "./store";

export const labels = ["", "iso", "archive", "kernel", "apps", "media"];
export const trackers = ["", "a.example", "b.example.org", "c.example", "tracker.d.example"];
export const tagLists = ["", "iso", "iso,linux", "seedbox", "Linux,seedbox"];

export function generator(seed: number) {
  let state = seed % 2 ** 31 || 1;
  const next = () => (state = (state * 1103515245 + 12345) % 2 ** 31) / 2 ** 31;
  return { next, int: (n: number) => Math.floor(next() * n), pick: <T>(list: readonly T[]) => list[Math.floor(next() * list.length)] };
}

const words = ["debian", "ubuntu", "arch", "fedora", "kernel", "linux", "iso", "dvd", "amd64", "arm64", "net", "live"];

/** One row's values by column name. */
function row(id: number, rand: ReturnType<typeof generator>): Record<string, unknown> {
  const size = 1e6 + rand.int(5e9);
  return {
    hash: id.toString(16).toUpperCase().padStart(40, "0"),
    name: `${rand.pick(words)}-${rand.pick(words)}-${id}`,
    size,
    completed: rand.next() < 0.5 ? size : rand.int(size),
    status: rand.pick(statuses as readonly Status[]),
    seeds: rand.int(50),
    peers: rand.int(90),
    down: rand.next() < 0.5 ? 0 : rand.int(1e6),
    up: rand.next() < 0.5 ? 0 : rand.int(1e6),
    eta: rand.next() < 0.3 ? null : rand.int(1e5),
    ratio: rand.int(40) / 10,
    label: rand.int(labels.length),
    added: 1795000000 + rand.int(1e6),
    tracker: rand.int(trackers.length),
    directory: rand.int(2),
    message: 0,
    uploaded: rand.int(1e9),
    finished: 0,
    queue: null,
    priority: rand.int(4),
    failing: rand.next() < 0.15,
    tags: rand.int(tagLists.length),
  };
}

function columns(ids: number[], rand: ReturnType<typeof generator>): unknown[][] {
  const rows = ids.map((id) => row(id, rand));
  return columnNames.map((name) => rows.map((r) => r[name]));
}

const dict = () => ({ labels: [...labels], trackers: [...trackers], directories: ["/downloads/a", "/downloads/b"], messages: [""], tags: [...tagLists] });
const base = { labels: labels.length, trackers: trackers.length, directories: 2, messages: 1, tags: tagLists.length };

export function randomStore(n: number, seed = 1, store = new LiveStore()): LiveStore {
  store.hello({ t: "hello", columns: [...columnNames] } as unknown as Hello);
  const ids = Array.from({ length: n }, (_, i) => i);
  store.snapshot({ t: "snapshot", epoch: `e${seed}`, seq: 0, ids, cols: columns(ids, generator(seed)), dict: dict() } as unknown as Snapshot);
  return store;
}

/** A delta that adds, removes and changes rows, including filter columns. */
export function randomDelta(store: LiveStore, seq: number, nextId: number, rand: ReturnType<typeof generator>): { delta: Delta; nextId: number } {
  const ids = [...store.slots()].map((slot) => store.slotId[slot]);
  const changed: Delta["changed"] = [];
  for (let k = 0; k < 20 && ids.length; k++) {
    const id = rand.pick(ids);
    const which = rand.int(7);
    const column = ["status", "label", "tracker", "failing", "down", "up", "tags"][which];
    const value =
      which === 0 ? rand.pick(statuses) : which === 1 ? rand.int(labels.length) : which === 2 ? rand.int(trackers.length) : which === 3 ? rand.next() < 0.5 : which === 6 ? rand.int(tagLists.length) : rand.next() < 0.5 ? 0 : rand.int(1e6);
    changed.push([id, columnNames.indexOf(column as (typeof columnNames)[number]), value]);
  }
  const added = [nextId, nextId + 1];
  const removed = ids.length > 10 ? [rand.pick(ids)] : [];
  const delta = {
    t: "delta", seq, added: { ids: added, cols: columns(added, rand) }, removed,
    changed: changed.filter((c) => !removed.includes(c[0] as number)),
    dict: { labels: [], trackers: [], directories: [], messages: [], tags: [] }, dictBase: base,
  } as unknown as Delta;
  return { delta, nextId: nextId + 2 };
}
