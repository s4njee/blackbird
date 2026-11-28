import { describe, expect, test } from "vitest";
import { footerFor } from "../features/sidebar/DiskFooter";
import { pressure, volumeFor } from "./disk";

const gib = 1024 ** 3;
const volumes = [
  { path: "/mnt", name: "/mnt", total: 100 * gib, free: 50 * gib },
  { path: "/mnt/data", name: "data", total: 8000 * gib, free: 4880 * gib },
  { path: "/srv", name: "/srv", total: null, free: null },
];

describe("disk footer (E18.6)", () => {
  test("picks the volume holding the default folder", () => {
    expect(volumeFor(volumes, "/mnt/data/downloads")?.name).toBe("data");
    expect(volumeFor(volumes, "/mnt/database")?.name).toBe("/mnt");
    expect(volumeFor(volumes, "/home/x")).toBeNull();
    expect(volumeFor(volumes, "")).toBeNull();
    expect(volumeFor([volumes[1]], "")?.name).toBe("data");
  });

  test("used / total, the fill, and pressure colours", () => {
    expect(footerFor(volumeFor(volumes, "/mnt/data/downloads"))).toEqual({ path: "data", text: "3.05 TiB / 7.81 TiB", used: 0.39, tone: "ok" });
    expect(footerFor(volumes[2])).toBeNull();
    expect(footerFor(null)).toBeNull();
    expect(pressure(0.74)).toBe("ok");
    expect(pressure(0.75)).toBe("warn");
    expect(pressure(0.9)).toBe("error");
  });
});
