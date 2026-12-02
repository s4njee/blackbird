import { flush } from "solid-js";
import { describe, expect, it } from "vitest";
import { draftOf, formatSpan, inherited, limitProgress, limitsOf, parseRatio, parseSpan, seedingSeconds } from "./limits";
import type { LiveStore } from "./live/store";

describe("share limit editors", () => {
  it("parses times and ratios, with empty to inherit and none for no limit", () => {
    expect(parseSpan("")).toBeUndefined();
    expect(parseSpan("90")).toBe(90);
    expect(parseSpan("36h")).toBe(2160);
    expect(parseSpan("1d 12h")).toBe(2160);
    expect(parseSpan("none")).toBe(-1);
    expect(parseSpan("0")).toBeNull();
    expect(parseSpan("soon")).toBeNull();
    expect(parseRatio("1.5")).toBe(1.5);
    expect(parseRatio("none")).toBe(-1);
    expect(parseRatio("0")).toBeNull();
    expect(formatSpan(4320)).toBe("3d");
    expect(formatSpan(90)).toBe("1h 30m");
    expect(formatSpan(-1)).toBe("none");
  });

  it("round-trips a draft and reports bad fields", () => {
    const limits = { ratio: 2, seedingMinutes: 4320, inactiveMinutes: -1, action: "remove" as const };
    expect(limitsOf(draftOf(limits))).toEqual({ limits });
    expect(limitsOf(draftOf(undefined))).toEqual({ limits: {} });
    const bad = limitsOf({ ratio: "x", seeding: "", inactive: "2 fortnights", action: "" });
    expect("problems" in bad && Object.keys(bad.problems)).toEqual(["ratio", "inactive"]);
  });

  it("inherits from the label, then the global level", () => {
    const levels = { global: { ratio: 2, seedingMinutes: 600 }, labels: { tv: { ratio: 1.5, action: "remove_data" as const } }, minimumSeedingMinutes: 0 };
    expect(inherited("tv", levels)).toEqual({
      ratio: { value: 1.5, from: "label" }, seeding: { value: 600, from: "global" }, inactive: undefined,
      action: { value: "remove_data", from: "label" },
    });
    expect(inherited("", { ...levels, global: { ratio: -1 } }).ratio).toBeUndefined();
    expect(inherited("", levels).ratio).toEqual({ value: 2, from: "rtorrent" });
  });
});

describe("limit progress", () => {
  const now = 1_800_000_000;
  const store = {
    size: [100, 100], completed: [100, 50], uploaded: [150, 0], finished: [now - 3600, 0], added: [now - 7200, now],
    hash: ["A".repeat(40), "B".repeat(40)], labelOf: () => "",
  } as unknown as LiveStore;

  it("is empty for incomplete torrents and with no limits", () => {
    expect(limitProgress(store, 1, now)).toBeNull();
    expect(seedingSeconds(store, 1, now)).toBe(-1);
    expect(seedingSeconds(store, 0, now)).toBe(3600);
    expect(limitProgress(store, 0, now)).toBeNull();
  });
});

describe("limit progress with limits", () => {
  it("takes the nearest of the ratio and seeding-time limits, and the torrent's own over its label's", async () => {
    const { setShareLimitData } = await import("./limits");
    const now = 1_800_000_000;
    const store = {
      size: [100, 100], completed: [100, 100], uploaded: [150, 50], finished: [now - 3600, now - 6 * 3600], added: [now, now],
      hash: ["A".repeat(40), "B".repeat(40)], labelOf: () => "tv",
    } as unknown as LiveStore;
    setShareLimitData({ global: { seedingMinutes: 600 }, labels: { tv: { ratio: 2 } }, minimumSeedingMinutes: 0 }, { ["A".repeat(40)]: { ratio: 3 } });
    flush();
    // A: ratio 1.5 of its own 3.00 (50%) beats 1h of 10h. B: 6h of 10h (60%) beats ratio 0.5 of the label's 2.00.
    expect(limitProgress(store, 0, now)).toEqual({ fraction: 0.5, text: "50%", title: "Ratio 1.50 of 3.00 (this torrent)" });
    expect(limitProgress(store, 1, now)).toMatchObject({ fraction: 0.6, text: "60%", title: "Seeded 6h 00m of 10h 00m (global)" });
    const { limitFraction } = await import("./limits");
    expect(limitFraction(store, 0, now)).toBe(0.5);
    expect(limitFraction(store, 1, now)).toBeCloseTo(0.6);
  });
});
