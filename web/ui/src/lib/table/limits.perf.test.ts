import { flush } from "solid-js";
import { describe, expect, test } from "vitest";
import console from "node:console";
import process from "node:process";
import { randomStore } from "../live/fixture";
import { setShareLimitData } from "../limits";
import { TorrentView } from "./view";

// Sorting by the Share limit column (E31.2). Run with `pnpm bench limits`.
function sortBy(n: number) {
  const store = randomStore(n, 8);
  const own: Record<string, { ratio: number }> = {};
  for (const slot of store.slots()) if (slot % 10 === 0) own[store.hash[slot]] = { ratio: 3 };
  const labels = Object.fromEntries(store.dict.labels.filter(Boolean).slice(0, 3).map((label) => [label, { ratio: 1.5 }]));
  setShareLimitData({ global: { ratio: 2, seedingMinutes: 7 * 1440 }, labels, minimumSeedingMinutes: 0 }, own);
  flush();
  const start = performance.now();
  const view = new TorrentView(store, {}, { column: "limit", descending: true });
  return { ms: performance.now() - start, shown: view.length };
}

describe.skipIf(!process.env.RSTORRENT_BENCH)("share limit column", () => {
  test("sorting by limit progress stays interactive", () => {
    const at10k = sortBy(10_000);
    const at50k = sortBy(50_000);
    console.log(`Sort by Share limit: 10k ${at10k.ms.toFixed(1)} ms, 50k ${at50k.ms.toFixed(1)} ms`);
    expect(at10k.shown).toBe(10_000);
    // WNFR-4: a sort repaints within 50 ms at 10k and 150 ms at 50k.
    expect(at10k.ms).toBeLessThan(50);
    expect(at50k.ms).toBeLessThan(150);
  });
});
