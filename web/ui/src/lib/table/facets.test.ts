import { describe, expect, test } from "vitest";
import { generator, labels, randomDelta, randomStore, tagLists, trackers } from "../live/fixture";
import type { Filter } from "../live/protocol";
import type { LiveStore } from "../live/store";
import { countFacets, labelEntries, tagEntries, trackerEntries } from "./facets";
import { compile, groupOf, statusTests, type StatusGroup } from "./filter";

const allTags = [...new Set(tagLists.flatMap((list) => (list ? list.split(",") : [])))];
const groups: StatusGroup[] = ["all", "downloading", "seeding", "stopped", "checking", "errored", "completed", "active", "inactive", "queued", "stalled"];

/** Rows matching a filter, the slow way. */
function brute(store: LiveStore, filter: Filter): number {
  const match = compile(filter);
  let n = 0;
  for (const slot of store.slots()) if (match(store, slot)) n++;
  return n;
}

function randomFilter(rand: ReturnType<typeof generator>): Filter {
  const f: Filter = {};
  if (rand.next() < 0.5) f.status = rand.pick(groups);
  if (rand.next() < 0.4) f.label = rand.pick(labels);
  const t = rand.next();
  if (t < 0.3) f.tracker = rand.pick(trackers);
  else if (t < 0.45) f.failing = true;
  if (rand.next() < 0.3) f.tag = rand.pick(allTags);
  if (rand.next() < 0.4) f.search = rand.pick(["deb", "ubuntu iso", "label:is", "tag:lin", "tracker:example", "status:seed", "path:/a", "x"]);
  return f;
}

describe("sidebar counts", () => {
  test("status counts match a full recount after random deltas (E18.1)", () => {
    const store = randomStore(400, 3);
    const rand = generator(7);
    let next = 400;
    for (let seq = 1; seq <= 40; seq++) {
      const step = randomDelta(store, seq, next, rand);
      next = step.nextId;
      store.delta(step.delta);
      const facets = countFacets(store, {}, true);
      const recount: Record<string, number> = { all: 0, downloading: 0, seeding: 0, stopped: 0, checking: 0, errored: 0, completed: 0, active: 0, inactive: 0, queued: 0, stalled: 0 };
      for (const slot of store.slots()) {
        recount.all++;
        recount[groupOf(store.statusOf(slot))]++;
        for (const group of ["completed", "active", "inactive", "queued", "stalled"] as const) if (statusTests[group](store, slot)) recount[group]++;
      }
      expect(facets.status).toEqual(recount);
      expect(facets.status.all).toBe(store.count);
    }
  });

  test("faceted counts equal a brute-force filter per item (E18.4)", () => {
    const store = randomStore(600, 11);
    const rand = generator(5);
    for (let round = 0; round < 60; round++) {
      const filter = randomFilter(rand);
      const facets = countFacets(store, filter, true);
      for (const g of groups) expect(facets.status[g], `${g} ${JSON.stringify(filter)}`).toBe(brute(store, { ...filter, status: g }));
      for (const label of labels) expect(facets.labels.get(label) ?? 0).toBe(brute(store, { ...filter, label }));
      for (const tracker of trackers) expect(facets.trackers.get(tracker) ?? 0).toBe(brute(store, { ...filter, tracker, failing: undefined }));
      expect(facets.failing).toBe(brute(store, { ...filter, tracker: undefined, failing: true }));
      expect(facets.tagTotal).toBe(brute(store, { ...filter, tag: undefined }));
      for (const tag of allTags) expect(facets.tags.get(tag) ?? 0, `tag ${tag} ${JSON.stringify(filter)}`).toBe(brute(store, { ...filter, tag }));
    }
  });

  test("unfaceted counts ignore the filter", () => {
    const store = randomStore(200, 2);
    const plain = countFacets(store, {}, true);
    const off = countFacets(store, { status: "seeding", label: "iso", search: "deb" }, false);
    expect(off.status).toEqual(plain.status);
    expect([...off.labels].sort()).toEqual([...plain.labels].sort());
    expect(off.failing).toBe(plain.failing);
  });

  test("labels list alphabetically with unlabeled last; trackers by count (E18.2, E18.3)", () => {
    const facets = {
      status: { all: 0, downloading: 0, seeding: 0, stopped: 0, checking: 0, errored: 0, completed: 0, active: 0, inactive: 0, queued: 0, stalled: 0 },
      labels: new Map([["media", 2], ["", 3], ["Apps", 1]]),
      trackers: new Map([["b.example", 2], ["a.example", 2], ["big.example", 9], ["", 4]]),
      tags: new Map([["seedbox", 3], ["Linux", 1], ["iso", 2], ["", 5]]),
      tagTotal: 10,
      failing: 0,
    };
    expect(labelEntries(facets)).toEqual([["Apps", 1], ["media", 2], ["", 3]]);
    expect(labelEntries({ ...facets, labels: new Map([["iso", 1]]) })).toEqual([["iso", 1]]);
    // The active item stays even when other filters leave it at zero.
    expect(labelEntries({ ...facets, labels: new Map([["iso", 1]]) }, "kernel")).toEqual([["iso", 1], ["kernel", 0]]);
    expect(trackerEntries(facets)).toEqual([["big.example", 9], ["a.example", 2], ["b.example", 2]]);
    expect(trackerEntries(facets, "gone.example").at(-1)).toEqual(["gone.example", 0]);
    expect(tagEntries(facets)).toEqual([["iso", 2], ["Linux", 1], ["seedbox", 3]]);
    expect(tagEntries(facets, "gone")).toContainEqual(["gone", 0]);
  });
});

describe("rate-based views (E29.1)", () => {
  test("Active and Inactive follow rate changes incrementally", async () => {
    const { TorrentView, comparator } = await import("./view");
    for (const status of ["active", "inactive", "completed"] as const) {
      const store = randomStore(300, 21);
      const view = new TorrentView(store, { status }, { column: "name", descending: false });
      const rand = generator(13);
      let next = 300;
      for (let seq = 1; seq <= 30; seq++) {
        const step = randomDelta(store, seq, next, rand);
        next = step.nextId;
        store.delta(step.delta);
        const expected = [...store.slots()].filter((s) => view.matches(s)).sort(comparator(store, view.state.sort));
        expect([...view.order.subarray(0, view.length)], `${status} after delta ${seq}`).toEqual(expected);
      }
    }
  });
});
