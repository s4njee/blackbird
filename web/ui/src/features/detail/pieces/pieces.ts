// The Pieces tab (E20.6): d.bitfield and d.chunks_seen decoded, and the
// piece map downsampled to the cells that fit the panel.

/** One entry per piece: 1 if we have it. The bitfield is hex, most significant bit first. */
export function parseHave(hex: string, count: number): Uint8Array {
  const out = new Uint8Array(count);
  for (let i = 0; i < count; i++) {
    const nibble = parseInt(hex[i >> 2] ?? "0", 16) || 0;
    out[i] = (nibble >> (3 - (i & 3))) & 1;
  }
  return out;
}

/** Peers seen with each piece: one hex byte per piece (capped at 255 by rtorrent). */
export function parseSeen(hex: string, count: number): Uint8Array {
  const out = new Uint8Array(count);
  for (let i = 0; i < count && i * 2 + 1 < hex.length; i++) out[i] = parseInt(hex.slice(i * 2, i * 2 + 2), 16) || 0;
  return out;
}

/** The fraction of pieces we have in each of `cells` equal runs. */
export function downsample(have: Uint8Array, cells: number): Float32Array {
  const n = Math.max(1, Math.min(cells, have.length));
  const out = new Float32Array(n);
  if (!have.length) return out;
  for (let c = 0; c < n; c++) {
    const from = Math.floor((c * have.length) / n);
    const to = Math.max(from + 1, Math.floor(((c + 1) * have.length) / n));
    let sum = 0;
    for (let i = from; i < to; i++) sum += have[i];
    out[c] = sum / (to - from);
  }
  return out;
}

/**
 * Distributed copies, as BitTorrent clients show "availability": the
 * rarest piece's count, plus the fraction of pieces seen more often.
 */
export function availability(seen: Uint8Array): number {
  if (!seen.length) return 0;
  let min = Infinity;
  for (const s of seen) min = Math.min(min, s);
  let above = 0;
  for (const s of seen) if (s > min) above++;
  return min + above / seen.length;
}

export type CellState = "have" | "partial" | "missing";

export function cellState(fraction: number): CellState {
  return fraction >= 1 ? "have" : fraction > 0 ? "partial" : "missing";
}
