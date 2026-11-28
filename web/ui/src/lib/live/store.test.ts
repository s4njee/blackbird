import { describe, expect, test } from "vitest";
import frames from "./testdata/fakelive-200.json";
import type { Delta, Hello, Snapshot } from "./protocol";
import { LiveStore, StreamGap, bit, type StoreEvent } from "./store";

const hello = frames[0] as unknown as Hello;
const snapshot = frames[1] as unknown as Snapshot;
const deltas = frames.filter((f) => f.t === "delta") as unknown as Delta[];

function loaded() {
  const store = new LiveStore();
  store.hello(hello);
  store.snapshot(snapshot);
  return store;
}

const empty = { labels: [], trackers: [], directories: [], messages: [] };
const zero = { labels: 0, trackers: 0, directories: 0, messages: 0 };
const noRows = { ids: [], cols: hello.columns.map(() => []) };

describe("LiveStore", () => {
  test("loads a recorded snapshot", () => {
    const store = loaded();
    expect(store.count).toBe(200);
    const slot = store.slotOf("0000000000000000000000000000000000000002")!;
    expect(store.name[slot]).toBe("ubuntu-26.04-desktop-amd64.iso [00002]");
    expect(store.labelOf(slot)).toBe("iso");
    expect(store.trackerOf(slot)).toBe("torrent.ubuntu.com");
    expect(store.statusOf(slot)).toBe("Checking");
    expect(Number.isNaN(store.eta[slot])).toBe(true);
  });

  test("applies recorded deltas in order and reports changed columns", () => {
    const store = loaded();
    const events: StoreEvent[] = [];
    store.subscribe((e) => events.push(e));
    for (const delta of deltas) store.delta(delta);
    const run = deltas[0].changed[0];
    const slot = store.slotOfId(run[0] as number)!;
    expect(events).toHaveLength(deltas.length);
    const first = events[0];
    expect(first.type === "delta" && first.changed.get(store.slotOfId(run[0] as number)!)! & bit.up).toBeTruthy();
    expect(store.seq).toBe(deltas.at(-1)!.seq);
    expect(store.slotId[slot]).toBe(run[0]);
  });

  test("a sequence gap throws", () => {
    const store = loaded();
    expect(() => store.delta({ ...deltas[1], seq: snapshot.seq + 2 })).toThrow(StreamGap);
  });

  test("dictionary additions skip entries a mid-interval snapshot already has", () => {
    const store = loaded();
    const labels = store.dict.labels.length;
    // The snapshot included "linux" at the end; the delta repeats it from its base.
    store.dict.labels.push("linux");
    const slot = store.slotOfId(5)!;
    store.delta({
      t: "delta", seq: snapshot.seq + 1, added: noRows, removed: [], dictBase: { ...zero, labels },
      changed: [[5, hello.columns.indexOf("label"), labels + 1]],
      dict: { ...empty, labels: ["linux", "kernel-rc"] },
    });
    expect(store.dict.labels.slice(labels)).toEqual(["linux", "kernel-rc"]);
    expect(store.labelOf(slot)).toBe("kernel-rc");
    expect(() =>
      store.delta({ t: "delta", seq: snapshot.seq + 2, added: noRows, removed: [], changed: [], dict: { ...empty, labels: ["x"] }, dictBase: { ...zero, labels: labels + 10 } }),
    ).toThrow(StreamGap);
  });

  test("adds, upserts and removes rows, reusing slots", () => {
    const store = loaded();
    const cols = snapshot.cols.map((col) => [col[0]]);
    cols[0] = ["F".repeat(40)];
    cols[1] = ["new.iso"];
    let events: StoreEvent[] = [];
    store.subscribe((e) => events.push(e));
    store.delta({ t: "delta", seq: snapshot.seq + 1, added: { ids: [900], cols }, removed: [0, 12345], changed: [], dict: empty, dictBase: zero });
    expect(store.count).toBe(200);
    expect(store.slotOf("0000000000000000000000000000000000000001")).toBeUndefined();
    const slot = store.slotOf("F".repeat(40))!;
    expect(store.name[slot]).toBe("new.iso");
    expect(events[0].type === "delta" && events[0].removed.length === 1 && events[0].added[0] === slot).toBe(true);
    // An added id that exists replaces the row.
    cols[1] = ["renamed.iso"];
    events = [];
    store.delta({ t: "delta", seq: snapshot.seq + 2, added: { ids: [900], cols }, removed: [], changed: [], dict: empty, dictBase: zero });
    expect(store.count).toBe(200);
    expect(store.name[store.slotOf("F".repeat(40))!]).toBe("renamed.iso");
  });

  test("resync ignores deltas until the next snapshot", () => {
    const store = loaded();
    store.clear();
    store.delta({ ...deltas[0], seq: 99999 }); // no gap error while waiting
    store.snapshot(snapshot);
    expect(store.ready).toBe(true);
  });
});
