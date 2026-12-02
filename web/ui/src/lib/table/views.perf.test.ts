import { describe, expect, test } from "vitest";
import console from "node:console";
import process from "node:process";
import type { Delta } from "../live/protocol";
import { columnNames } from "../live/store";
import { generator, randomStore } from "../live/fixture";
import { countFacets } from "./facets";
import { TorrentView } from "./view";

// One live update while Active is chosen: the delta re-sorts rows whose
// rates changed, then the sidebar recounts. Run with `pnpm bench views`.
function update(n: number, changes: number) {
  const store = randomStore(n, 8);
  const view = new TorrentView(store, { status: "active" }, { column: "down", descending: true });
  const rand = generator(99);
  const ids = [...store.slots()].map((slot) => store.slotId[slot]);
  const down = columnNames.indexOf("down");
  const up = columnNames.indexOf("up");
  const viewTimes: number[] = [];
  const countTimes: number[] = [];
  for (let seq = 1; seq <= 20; seq++) {
    const changed: Delta["changed"] = [];
    for (let k = 0; k < changes; k++) {
      const id = ids[rand.int(ids.length)];
      changed.push([id, down, rand.next() < 0.3 ? 0 : rand.int(5e6), up, rand.next() < 0.5 ? 0 : rand.int(1e6)]);
    }
    const delta = { t: "delta", seq, added: { ids: [], cols: columnNames.map(() => []) }, removed: [], changed,
      dict: { labels: [], trackers: [], directories: [], messages: [], tags: [] },
      dictBase: { labels: store.dict.labels.length, trackers: store.dict.trackers.length, directories: store.dict.directories.length, messages: store.dict.messages.length, tags: store.dict.tags.length } } as Delta;
    let start = performance.now();
    store.delta(delta); // the view merges inside the store's event
    viewTimes.push(performance.now() - start);
    start = performance.now();
    countFacets(store, view.state.filter, true);
    countTimes.push(performance.now() - start);
  }
  const p95 = (list: number[]) => list.sort((a, b) => a - b)[Math.floor(list.length * 0.95)];
  return { view: p95(viewTimes), counts: p95(countTimes), shown: view.length };
}

describe.skipIf(!process.env.RSTORRENT_BENCH)("rate-based views", () => {
  test("Active stays within WNFR-5 per update (E29.1)", () => {
    const at10k = update(10_000, 2_500);
    const at50k = update(50_000, 5_000);
    console.log(`Active view p95: 10k (2.5k rate changes) apply ${at10k.view.toFixed(2)} ms + counts ${at10k.counts.toFixed(2)} ms; 50k (5k changes) apply ${at50k.view.toFixed(2)} ms + counts ${at50k.counts.toFixed(2)} ms`);
    expect(at10k.view + at10k.counts).toBeLessThan(16);
    expect(at50k.view + at50k.counts).toBeLessThan(16);
  });
});
