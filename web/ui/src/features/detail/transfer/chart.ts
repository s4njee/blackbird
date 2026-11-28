// The Transfer tab's chart (E20.5): five minutes of per-second rates,
// with idle seconds filled in, scaled into an SVG box.
import type { HistoryPoint } from "../../../lib/live/protocol";

export const chartSeconds = 300;

/** Per-second down and up rates for the window ending at `now` (Unix seconds); missing seconds were idle. */
export function series(points: readonly HistoryPoint[], now: number, seconds = chartSeconds) {
  const down = new Float64Array(seconds);
  const up = new Float64Array(seconds);
  const start = now - seconds + 1;
  for (const p of points) {
    const i = p.ts - start;
    if (i >= 0 && i < seconds) {
      down[i] = p.down;
      up[i] = p.up;
    }
  }
  return { down, up, start };
}

/** A round axis maximum at or above n bytes/s: 1, 2, 2.5 or 5 times a power of ten of the binary unit it reads in (B, KiB, MiB…). */
export function niceMax(n: number): number {
  if (n <= 0) return 1;
  const unit = 1024 ** Math.max(0, Math.floor(Math.log(n) / Math.log(1024)));
  const v = n / unit;
  const power = 10 ** Math.floor(Math.log10(v));
  for (const step of [1, 2, 2.5, 5, 10]) if (step * power >= v - 1e-9) return step * power * unit;
  return 10 * power * unit;
}

export interface Geometry {
  max: number;
  downLine: string;
  downArea: string;
  upLine: string;
  /** Gridline y positions (quarters of the height). */
  grid: number[];
  peak: { x: number; y: number; value: number; series: "down" | "up" } | null;
}

function line(values: Float64Array, width: number, height: number, max: number): string {
  const n = values.length;
  const step = n > 1 ? width / (n - 1) : 0;
  let d = "";
  for (let i = 0; i < n; i++) {
    const x = Math.round(i * step * 10) / 10;
    const y = Math.round((height - (values[i] / max) * height) * 10) / 10;
    d += `${i ? "L" : "M"}${x} ${y}`;
  }
  return d;
}

export function geometry(down: Float64Array, up: Float64Array, width: number, height: number): Geometry {
  let peakValue = 0;
  let peakIndex = -1;
  let peakSeries: "down" | "up" = "down";
  for (let i = 0; i < down.length; i++) {
    if (down[i] > peakValue) [peakValue, peakIndex, peakSeries] = [down[i], i, "down"];
    if (up[i] > peakValue) [peakValue, peakIndex, peakSeries] = [up[i], i, "up"];
  }
  const max = niceMax(peakValue);
  const downLine = line(down, width, height, max);
  const step = down.length > 1 ? width / (down.length - 1) : 0;
  return {
    max,
    downLine,
    downArea: down.length ? `${downLine}L${width} ${height}L0 ${height}Z` : "",
    upLine: line(up, width, height, max),
    grid: [0.25, 0.5, 0.75].map((f) => Math.round(height * f * 10) / 10),
    peak: peakIndex < 0 ? null : { x: peakIndex * step, y: height - (peakValue / max) * height, value: peakValue, series: peakSeries },
  };
}

/** The sample index under an x position. */
export function indexAt(x: number, width: number, count = chartSeconds): number {
  return Math.max(0, Math.min(count - 1, Math.round((x / width) * (count - 1))));
}
