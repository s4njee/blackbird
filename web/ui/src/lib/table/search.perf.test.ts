import { describe, expect, test } from "vitest";
import console from "node:console";
import process from "node:process";
import { randomStore } from "../live/fixture";
import { countFacets } from "./facets";
import { TorrentView } from "./view";

// One keystroke's work once the 150 ms debounce fires: refilter and sort
// the view, then recount the sidebar. Run with `pnpm bench search`.
function keystrokes(n: number): { view: number; counts: number } {
  const store = randomStore(n, 4);
  const view = new TorrentView(store);
  const typed = ["d", "de", "deb", "debi", "debia", "debian", "debian a", "debian am", "debian amd", "label:i", "tracker:ex", "x"];
  const viewTimes: number[] = [];
  const countTimes: number[] = [];
  for (let round = 0; round < 5; round++) {
    for (const search of typed) {
      let start = performance.now();
      view.setFilter({ search });
      viewTimes.push(performance.now() - start);
      start = performance.now();
      countFacets(store, { search }, true);
      countTimes.push(performance.now() - start);
    }
  }
  const p95 = (list: number[]) => list.sort((a, b) => a - b)[Math.floor(list.length * 0.95)];
  return { view: p95(viewTimes), counts: p95(countTimes) };
}

describe.skipIf(!process.env.BLACKBIRD_BENCH)("search performance", () => {
  test("per-keystroke compute within WNFR-5 (E18.5)", () => {
    const at10k = keystrokes(10_000);
    const at50k = keystrokes(50_000);
    console.log(`search p95: 10k view ${at10k.view.toFixed(2)} ms + counts ${at10k.counts.toFixed(2)} ms; 50k view ${at50k.view.toFixed(2)} ms + counts ${at50k.counts.toFixed(2)} ms`);
    expect(at10k.view + at10k.counts).toBeLessThan(16);
  });
});
