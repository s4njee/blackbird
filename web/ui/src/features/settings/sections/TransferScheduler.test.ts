import { describe, expect, it } from "vitest";
import type { TransferSchedule } from "../../../lib/live/protocol";
import { applyTransferRange } from "./TransferScheduler";

const empty = () => Array.from({ length: 168 }, () => "legacy") as TransferSchedule["hours"];

describe("transfer scheduler range editing", () => {
  it("applies one range across multiple days without changing the input", () => {
    const week = empty();
    const next = applyTransferRange(week, [0, 1, 2, 3, 4], 9, 17, "seed");
    expect(next.filter((mode) => mode === "seed")).toHaveLength(40);
    expect(next[9]).toBe("seed");
    expect(next[17]).toBe("legacy");
    expect(next[5 * 24 + 10]).toBe("legacy");
    expect(week[9]).toBe("legacy");
  });

  it("applies an overnight block across the week boundary", () => {
    const next = applyTransferRange(empty(), [6], 22, 2, "pause");
    expect(next.slice(166)).toEqual(["pause", "pause"]);
    expect(next.slice(0, 3)).toEqual(["pause", "pause", "legacy"]);
    expect(applyTransferRange(next, [1], 0, 24, "normal").slice(24, 48)).toEqual(Array(24).fill("normal"));
  });
});
