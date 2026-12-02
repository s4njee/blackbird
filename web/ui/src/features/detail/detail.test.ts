import { describe, expect, test } from "vitest";
import { buildTree, flatten } from "./files/tree";
import { availability, cellState, downsample, parseHave, parseSeen } from "./pieces/piecemap";
import { geometry, indexAt, niceMax, series } from "./transfer/chart";

describe("files tree (E20.2)", () => {
  const files = [
    { path: "Show/S01/e1.mkv", size: 100, done: 100, priority: "normal" as const },
    { path: "Show/S01/e2.mkv", size: 200, done: 50, priority: "high" as const },
    { path: "Show/notes.txt", size: 10, done: 0, priority: "skip" as const },
    { path: "cover.jpg", size: 5, done: 5, priority: "normal" as const },
  ];

  test("folders roll up size, progress and priority", () => {
    const [show, cover] = buildTree(files);
    expect(show).toMatchObject({ name: "Show", depth: 0, index: -1, size: 310, done: 150, priority: "mixed", files: [0, 1, 2] });
    expect(show.children[0]).toMatchObject({ name: "S01", depth: 1, size: 300, files: [0, 1] });
    expect(show.children[0].children.map((f) => [f.name, f.depth, f.index])).toEqual([["e1.mkv", 2, 0], ["e2.mkv", 2, 1]]);
    expect(cover).toMatchObject({ name: "cover.jpg", depth: 0, index: 3 });
  });

  test("collapsed folders hide their rows; single files are flat", () => {
    const tree = buildTree(files);
    expect(flatten(tree, new Set()).map((n) => n.name)).toEqual(["Show", "S01", "e1.mkv", "e2.mkv", "notes.txt", "cover.jpg"]);
    expect(flatten(tree, new Set(["Show/S01/"])).map((n) => n.name)).toEqual(["Show", "S01", "notes.txt", "cover.jpg"]);
    expect(flatten(buildTree([{ path: "debian.iso", size: 1, done: 0, priority: "normal" }]), new Set())).toHaveLength(1);
  });

  test("10k files build and flatten quickly", () => {
    const many = Array.from({ length: 10_000 }, (_, i) => ({ path: `d${i % 50}/f${i}.bin`, size: 1, done: i % 2, priority: "normal" as const }));
    const start = performance.now();
    const rows = flatten(buildTree(many), new Set());
    expect(rows).toHaveLength(10_050);
    expect(performance.now() - start).toBeLessThan(100);
  });
});

describe("transfer chart (E20.5)", () => {
  test("idle seconds are zero and the window ends now", () => {
    const { down, up } = series([{ ts: 1000, down: 50, up: 5 }, { ts: 600, down: 9, up: 9 }], 1000, 300);
    expect(down[299]).toBe(50);
    expect(up[299]).toBe(5);
    expect(down.slice(0, 299).every((v) => v === 0)).toBe(true);
  });

  test("axis maximum, lines, area, gridlines and peak", () => {
    expect(niceMax(0)).toBe(1);
    expect(niceMax(730)).toBe(1000);
    expect(niceMax(1800)).toBe(2 * 1024);
    expect(niceMax(2300)).toBe(2.5 * 1024);
    expect(niceMax(6.96 * 1024 ** 2)).toBe(10 * 1024 ** 2);
    expect(niceMax(1.5 * 1024 ** 2)).toBe(2 * 1024 ** 2);
    const down = Float64Array.from([0, 50, 100]);
    const up = Float64Array.from([10, 0, 0]);
    const g = geometry(down, up, 200, 100);
    expect(g.max).toBe(100);
    expect(g.downLine).toBe("M0 100L100 50L200 0");
    expect(g.downArea).toBe("M0 100L100 50L200 0L200 100L0 100Z");
    expect(g.upLine).toBe("M0 90L100 100L200 100");
    expect(g.grid).toEqual([25, 50, 75]);
    expect(g.peak).toEqual({ x: 200, y: 0, value: 100, series: "down" });
    expect(geometry(new Float64Array(3), new Float64Array(3), 200, 100).peak).toBeNull();
    expect(indexAt(100, 200, 3)).toBe(1);
    expect(indexAt(-5, 200, 3)).toBe(0);
  });
});

describe("piece map (E20.6)", () => {
  test("bitfield and seen counts decode", () => {
    expect([...parseHave("c0", 4)]).toEqual([1, 1, 0, 0]);
    expect([...parseHave("f8", 5)]).toEqual([1, 1, 1, 1, 1]);
    expect([...parseSeen("0102ff", 3)]).toEqual([1, 2, 255]);
  });

  test("downsampling keeps the fraction per cell", () => {
    const have = parseHave("f0f0", 16);
    expect([...downsample(have, 4)]).toEqual([1, 0, 1, 0]);
    expect([...downsample(have, 2)]).toEqual([0.5, 0.5]);
    // More cells than pieces: one cell per piece.
    expect(downsample(parseHave("80", 3), 100)).toHaveLength(3);
    expect(cellState(1)).toBe("have");
    expect(cellState(0.4)).toBe("partial");
    expect(cellState(0)).toBe("missing");
  });

  test("availability is the rarest count plus the share seen more often", () => {
    expect(availability(Uint8Array.from([2, 2, 3, 4]))).toBe(2.5);
    expect(availability(Uint8Array.from([0, 1, 1, 1]))).toBe(0.75);
    expect(availability(new Uint8Array(0))).toBe(0);
  });
});
