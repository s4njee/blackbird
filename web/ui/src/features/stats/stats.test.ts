import { describe, expect, it } from "vitest";
import type { GlobalData, Stats } from "../../lib/live/protocol";
import { labelUsage, statCards, volumeUsage } from "./model";
import { geometry } from "../detail/transfer/chart";
import { throughputWindow } from "./Throughput";

describe("statistics", () => {
  it("shows the unfiltered totals, live ratio, and free space from known volumes", () => {
    const global: GlobalData = { down: 4096, up: 2048, downLimit: 0, upLimit: 0, altLimits: false, downloaded: 4096, uploaded: 8192,
      dhtNodes: null, port: null, uptime: null, connected: true, queueLease: null };
    const summary: Stats = { volumes: [{ path: "/a", total: 8192, free: 2048, name: "a" }, { path: "/b", total: null, free: null, name: "b" }],
      labels: [], uploaded: 0, downloaded: 0, uptime: null };
    const cards = statCards(global, { all: 50, downloading: 3, seeding: 20, stopped: 26, errored: 1 }, summary);
    expect(cards.map((card) => [card.value, card.detail])).toEqual([
      ["4.00 KiB/s", "3 active"], ["2.00 KiB/s", "20 seeding"], ["2.00", "8.00 KiB up / 4.00 KiB down"],
      ["50", "26 stopped · 1 errored"], ["2.00 KiB", "of 8.00 KiB across 1 volume"],
    ]);
    expect(statCards(null, { all: 0, downloading: 0, seeding: 0, stopped: 0, errored: 0 }, undefined)[4].value).toBe("—");
  });
});

describe("throughput geometry", () => {
  it("retains one hour, fills elapsed seconds and marks the true peak", () => {
    const data = throughputWindow([{ ts: 1, down: 999, up: 999 }, { ts: 3, down: 15, up: 2 }, { ts: 3602, down: 5, up: 40 }])!;
    expect(data.start).toBe(3);
    expect(data.down.length).toBe(3600);
    expect(data.down[0]).toBe(15);
    expect(data.down[1]).toBe(0);
    expect(data.up[3599]).toBe(40);
    const shape = geometry(data.down, data.up, 1180, 220);
    expect(shape.grid).toEqual([55, 110, 165]);
    expect(shape.peak).toMatchObject({ x: 1180, value: 40, series: "up" });
    expect(shape.downArea).toMatch(/L1180 220L0 220Z$/);
  });
});

it("marks volume thresholds and scales labels by the largest allocation", () => {
  const used = (free: number | null) => volumeUsage({ path: "/data", total: 1000, free, name: "data" });
  expect(used(251)?.tone).toBe("ok");
  expect(used(250)?.tone).toBe("warn");
  expect(used(100)?.tone).toBe("error");
  expect(used(null)).toBeNull();
  expect(labelUsage([{ label: "small", bytes: 10 }, { label: "large", bytes: 40 }, { label: "", bytes: 0 }])).toEqual([
    { label: "large", bytes: 40, fraction: 1 }, { label: "small", bytes: 10, fraction: 0.25 }, { label: "", bytes: 0, fraction: 0 },
  ]);
  expect(labelUsage([{ label: "", bytes: 0 }])[0].fraction).toBe(0);
});
