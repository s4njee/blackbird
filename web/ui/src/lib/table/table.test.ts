import { describe, expect, test } from "vitest";
import type { Delta, Hello, Snapshot } from "../live/protocol";
import { LiveStore, columnNames } from "../live/store";
import { decodeLayout, defaultLayout, encodeLayout, shownColumns } from "./columns";
import * as format from "./format";
import { Selection, selectorThreshold } from "./selection";
import { TorrentView, comparator } from "./view";

describe("format", () => {
  test("sizes and rates in binary units, three significant digits", () => {
    expect(format.bytes(3.74 * 1024 ** 3)).toBe("3.74 GiB");
    expect(format.bytes(212 * 1024 ** 3)).toBe("212 GiB");
    expect(format.bytes(44.8 * 1024 ** 3)).toBe("44.8 GiB");
    expect(format.bytes(148 * 1024 ** 2)).toBe("148 MiB");
    expect(format.bytes(980)).toBe("980 B");
    expect(format.bytes(1023.9 * 1024)).toBe("1.00 MiB");
    expect(format.rate(12.4 * 1024 ** 2)).toBe("12.4 MiB/s");
    expect(format.rate(0)).toBe("—");
  });

  test("ETA, ratio, dates and counts as in frame 1a", () => {
    expect(format.eta(252, true)).toBe("4m 12s");
    expect(format.eta(2 * 86400 + 4 * 3600 + 50, true)).toBe("2d 04h");
    expect(format.eta(5 * 3600 + 180, true)).toBe("5h 03m");
    expect(format.eta(NaN, true)).toBe("∞");
    expect(format.eta(NaN, false)).toBe("—");
    expect(format.ratio(2.4049)).toBe("2.40");
    const now = new Date(2026, 10, 28, 15, 0);
    expect(format.added(new Date(2026, 10, 28, 12, 4).getTime() / 1000, now)).toBe("12:04 today");
    expect(format.added(new Date(2026, 7, 30, 9, 0).getTime() / 1000, now)).toBe("Aug 30");
    expect(format.added(new Date(2025, 7, 30, 9, 0).getTime() / 1000, now)).toBe("Aug 30, 2025");
    expect(format.count(1204)).toBe("1,204");
  });

  test("status texts, tones, swarm and labels", () => {
    expect(format.statusText("Paused", 0.5, "")).toBe("Stopped");
    expect(format.statusText("Checking", 0.42, "")).toBe("Checking 42%");
    expect(format.statusText("Errored", 0, "Tracker: timed out")).toBe("Tracker error");
    expect(format.statusText("Errored", 0, "Storage error")).toBe("Error");
    expect(format.statusTone("Errored")).toBe("error");
    expect(format.statusTone("Queued")).toBe("stopped");
    expect(format.statusTone("Seeding")).toBe("complete");
    expect(format.statusTone("Downloading")).toBe("active");
    expect(format.swarm(38, 112, false)).toBe("38 / 112");
    expect(format.swarm(0, 44, true)).toBe("— / 44");
    expect(format.labelTone("iso")).toBe("accent");
    expect(format.labelTone("kernel")).toBe("up");
    expect(format.labelTone("photos")).toBe(format.labelTone("photos"));
  });
});

const hello = { t: "hello", columns: [...columnNames] } as unknown as Hello;
const statuses = ["Seeding", "Downloading", "Paused", "Stalled", "Completed", "Errored", "Queued", "Checking"];

function rowCols(ids: number[], seed: number) {
  return [
    ids.map((i) => i.toString(16).toUpperCase().padStart(40, "0")),
    ids.map((i) => `torrent ${(i * 7919 + seed) % 97}`),
    ids.map((i) => ((i * 31 + seed) % 50) * 1e6 + 1),
    ids.map((i) => ((i * 17 + seed) % 50) * 1e6),
    ids.map((i) => statuses[(i + seed) % statuses.length]),
    ids.map((i) => i % 7), ids.map((i) => i % 11),
    ids.map((i) => ((i * 13 + seed) % 9) * 1000), ids.map((i) => (i % 5) * 100),
    ids.map((i) => ((i + seed) % 4 ? i * 10 : null)), ids.map((i) => (i % 30) / 10),
    ids.map((i) => (i + seed) % 3), ids.map((i) => 1795000000 + ((i * 101 + seed) % 500)),
    ids.map((i) => i % 2), ids.map(() => 0), ids.map(() => 0),
    ids.map((i) => i * 5), ids.map(() => 0), ids.map((i) => (i % 3 ? null : i)), ids.map((i) => i % 4),
  ];
}

function loaded(n: number) {
  const store = new LiveStore();
  store.hello(hello);
  const ids = Array.from({ length: n }, (_, i) => i);
  store.snapshot({ t: "snapshot", epoch: "e", seq: 0, ids, cols: rowCols(ids, 0),
    dict: { labels: ["", "iso", "archive"], trackers: ["a.example", "b.example"], directories: ["/d"], messages: [""], tags: [] } } as unknown as Snapshot);
  return store;
}

function fullOrder(view: TorrentView): number[] {
  const slots = [...view.store.slots()].filter((s) => view.matches(s));
  return slots.sort(comparator(view.store, view.state.sort));
}

describe("view", () => {
  test("incremental updates equal a full sort after random deltas", () => {
    const store = loaded(300);
    const view = new TorrentView(store, { status: "downloading" }, { column: "size", descending: true });
    let seed = 1;
    let next = 300;
    const random = () => (seed = (seed * 1103515245 + 12345) % 2 ** 31) / 2 ** 31;
    for (let step = 0; step < 60; step++) {
      const changed: Delta["changed"] = [];
      for (let k = 0; k < 20; k++) {
        const id = Math.floor(random() * next);
        const column = [2, 3, 4, 1, 7][Math.floor(random() * 5)];
        const value = column === 4 ? statuses[Math.floor(random() * statuses.length)] : column === 1 ? `torrent ${Math.floor(random() * 50)}` : Math.floor(random() * 5e7);
        changed.push([id, column, value]);
      }
      const added = [next++, next++];
      const removed = [Math.floor(random() * next), Math.floor(random() * next)];
      store.delta({ t: "delta", seq: step + 1, added: { ids: added, cols: rowCols(added, step) }, removed, changed,
        dict: { labels: [], trackers: [], directories: [], messages: [], tags: [] }, dictBase: { labels: 3, trackers: 2, directories: 1, messages: 1, tags: 0 } } as Delta);
      expect([...view.order.subarray(0, view.length)]).toEqual(fullOrder(view));
      if (step === 30) view.setSort({ column: "status", descending: false });
    }
  });

  test("rates-only changes leave the order alone; filters and sort apply", () => {
    const store = loaded(50);
    const view = new TorrentView(store);
    const before = view.version();
    store.delta({ t: "delta", seq: 1, added: { ids: [], cols: columnNames.map(() => []) }, removed: [], changed: [[3, 7, 999]],
      dict: { labels: [], trackers: [], directories: [], messages: [], tags: [] }, dictBase: { labels: 3, trackers: 2, directories: 1, messages: 1, tags: 0 } } as Delta);
    expect(view.version()).toBe(before);
    view.setFilter({ label: "iso", search: "torrent" });
    expect([...view.order.subarray(0, view.length)].every((s) => store.labelOf(s) === "iso")).toBe(true);
    view.setSort({ column: "eta", descending: true });
    const etas = [...view.order.subarray(0, view.length)].map((s) => store.eta[s]);
    const known = etas.filter((e) => !Number.isNaN(e));
    expect(etas.slice(known.length).every(Number.isNaN)).toBe(true); // unknown last even when descending
    expect(known).toEqual([...known].sort((a, b) => b - a));
  });
});

describe("selection", () => {
  test("click, toggle, range, keyboard and targets", () => {
    const store = loaded(20);
    const view = new TorrentView(store, {}, { column: "hash", descending: false });
    const sel = new Selection(view);
    const hash = (i: number) => store.hash[view.order[i]];
    sel.click(hash(2));
    sel.click(hash(5), { range: true });
    expect(sel.count()).toBe(4);
    sel.click(hash(3), { toggle: true });
    expect(sel.count()).toBe(3);
    sel.move(1, false);
    expect(sel.selectedHashes()).toEqual([hash(4)]);
    sel.move(2, true);
    expect(sel.count()).toBe(3);
    expect(sel.targets()).toEqual({ hashes: [hash(4), hash(5), hash(6)] });
    sel.contextClick(hash(5));
    expect(sel.count()).toBe(3);
    sel.contextClick(hash(10));
    expect(sel.selectedHashes()).toEqual([hash(10)]);
    // Survives a re-sort: held by hash.
    view.setSort({ column: "size", descending: true });
    expect(sel.isSelected(store.slotOf(hash(10))!)).toBe(false); // hash() reads the new order…
    expect(sel.selectedHashes()).toHaveLength(1);
  });

  test("select all becomes a selector above the threshold", () => {
    const store = loaded(selectorThreshold + 50);
    const view = new TorrentView(store, { status: "seeding" });
    const sel = new Selection(view);
    view.setFilter({});
    sel.selectAll();
    expect(sel.targets()).toEqual({ selector: { filter: {}, except: [] } });
    sel.click(store.hash[view.order[0]], { toggle: true });
    expect(sel.targets()).toEqual({ selector: { filter: {}, except: [store.hash[view.order[0]]] } });
    expect(sel.count()).toBe(selectorThreshold + 49);
    const small = new TorrentView(store, { status: "errored" });
    const few = new Selection(small);
    few.selectAll();
    expect("hashes" in few.targets()!).toBe(true);
  });
});

describe("columns", () => {
  test("layout round-trips through prefs and narrows", () => {
    const layout = defaultLayout();
    layout.widths.size = 90;
    layout.order.push("hash");
    const saved = encodeLayout(layout);
    expect(saved.slice(0, 2)).toEqual(["name", "size:90"]);
    expect(decodeLayout(saved)).toEqual(layout);
    expect(decodeLayout(["bogus", "size:10"]).order).toEqual(["name", "size"]);
    expect(decodeLayout(["size:10"]).widths.size).toBe(56); // clamped to the minimum
    expect(shownColumns(layout, 1280)).toContain("tracker");
    expect(shownColumns(layout, 880)).not.toContain("tracker");
    expect(shownColumns(layout, 700)).not.toContain("ratio");
  });
});
