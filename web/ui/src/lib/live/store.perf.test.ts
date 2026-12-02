import { describe, expect, test } from "vitest";
import console from "node:console";
import process from "node:process";
import type { Delta, Hello, Snapshot } from "./protocol";
import { LiveStore } from "./store";

const columns = ["hash", "name", "size", "completed", "status", "seeds", "peers", "down", "up", "eta", "ratio", "label", "added", "tracker", "directory", "message"];
const hello = { t: "hello", columns } as unknown as Hello;
const statuses = ["Seeding", "Downloading", "Paused", "Stalled", "Completed"];

function snapshotJSON(n: number): string {
  const ids = Array.from({ length: n }, (_, i) => i);
  const cols = [
    ids.map((i) => i.toString(16).toUpperCase().padStart(40, "0")),
    ids.map((i) => `debian-13.1.0-amd64-DVD-${i}.iso`),
    ids.map((i) => 1e9 + i),
    ids.map((i) => i * 1000),
    ids.map((i) => statuses[i % 5]),
    ids.map((i) => i % 40),
    ids.map((i) => i % 90),
    ids.map((i) => (i % 7) * 1000),
    ids.map((i) => (i % 5) * 500),
    ids.map((i) => (i % 3 ? i : null)),
    ids.map((i) => (i % 100) / 10),
    ids.map((i) => i % 6),
    ids.map((i) => 1795000000 + i),
    ids.map((i) => i % 5),
    ids.map((i) => i % 3),
    ids.map(() => 0),
  ];
  return JSON.stringify({ t: "snapshot", epoch: "e", seq: 1, ids, cols, dict: {
    labels: ["", "iso", "archive", "kernel", "apps", "media"],
    trackers: ["", "a.example", "b.example", "c.example", "d.example"],
    directories: ["/mnt/a", "/mnt/b", "/mnt/c"], messages: [""],
  } });
}

function deltaFor(n: number, changes: number, seq: number): Delta {
  const changed = Array.from({ length: changes }, (_, i) => [(i * 7) % n, 7, i * 3, 8, i, 9, i % 2 ? null : i]) as Delta["changed"];
  return { t: "delta", seq, added: { ids: [], cols: columns.map(() => []) }, removed: [], changed,
    dict: { labels: [], trackers: [], directories: [], messages: [], tags: [] },
    dictBase: { labels: 6, trackers: 5, directories: 3, messages: 1, tags: 0 } };
}

// Medians on the development machine; run with `pnpm bench`.
function median(runs: number, fn: () => void): number {
  const times: number[] = [];
  for (let i = 0; i < runs; i++) {
    const start = performance.now();
    fn();
    times.push(performance.now() - start);
  }
  times.sort((a, b) => a - b);
  return times[Math.floor(times.length / 2)];
}

describe.skipIf(!process.env.RSTORRENT_BENCH)("live store performance", () => {
  test("delta and snapshot budgets (E17.1)", () => {
    const text10k = snapshotJSON(10_000);
    const text50k = snapshotJSON(50_000);
    const store = new LiveStore();
    store.hello(hello);
    store.snapshot(JSON.parse(text10k) as Snapshot);
    let seq = 1;
    const delta = median(30, () => store.delta(deltaFor(10_000, 2500, ++seq)));
    const load10k = median(10, () => {
      const s = new LiveStore();
      s.hello(hello);
      s.snapshot(JSON.parse(text10k) as Snapshot);
    });
    const load50k = median(5, () => {
      const s = new LiveStore();
      s.hello(hello);
      s.snapshot(JSON.parse(text50k) as Snapshot);
    });
    console.log(`2,500-change delta at 10k: ${delta.toFixed(2)} ms (budget 4)`);
    console.log(`10k snapshot decode + load: ${load10k.toFixed(1)} ms`);
    console.log(`50k snapshot decode + load: ${load50k.toFixed(1)} ms (budget 400)`);
    expect(delta).toBeLessThan(4);
    expect(load50k).toBeLessThan(400);
  });
});
