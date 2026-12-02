import { createEffect, createMemo, createSignal, onSettled } from "solid-js";
import type { Pieces } from "../../../lib/live/protocol";
import { bytes, count } from "../../../lib/table/format";
import { availability, cellState, downsample, parseHave, parseSeen } from "./piecemap";

const cell = 6;
const gap = 1;

/** Pieces tab (E20.6): the piece map on a canvas, and availability. */
export function PiecesTab(props: { pieces: Pieces }) {
  const [size, setSize] = createSignal({ width: 600, height: 160 }, { ownedWrite: true });
  let box: HTMLDivElement | undefined;
  let canvas: HTMLCanvasElement | undefined;
  onSettled(() => {
    const observer = new ResizeObserver(() => box && setSize({ width: Math.max(60, box.clientWidth), height: Math.max(cell, box.clientHeight) }));
    if (box) observer.observe(box);
    return () => observer.disconnect();
  });

  const have = createMemo(() => parseHave(props.pieces.have, props.pieces.count));
  const seen = createMemo(() => parseSeen(props.pieces.availability, props.pieces.count));
  const haveCount = createMemo(() => have().reduce((n, b) => n + b, 0));
  const copies = createMemo(() => availability(seen()));
  const seenShare = createMemo(() => (seen().length ? seen().filter((s) => s > 0).length / seen().length : 0));
  const grid = createMemo(() => {
    const columns = Math.max(1, Math.floor((size().width + gap) / (cell + gap)));
    const rows = Math.max(1, Math.floor((size().height + gap) / (cell + gap)));
    const cells = downsample(have(), columns * rows);
    return { columns, rows: Math.ceil(cells.length / columns), cells };
  });

  // Colours come from the design tokens, so the map follows the theme.
  createEffect(
    () => grid(),
    ({ columns, rows, cells }) => {
      if (!canvas) return;
      const ratio = window.devicePixelRatio || 1;
      const width = columns * (cell + gap) - gap;
      const height = rows * (cell + gap) - gap;
      canvas.width = Math.round(width * ratio);
      canvas.height = Math.round(height * ratio);
      canvas.style.width = `${width}px`;
      canvas.style.height = `${height}px`;
      const ctx = canvas.getContext("2d");
      if (!ctx) return;
      const css = getComputedStyle(canvas);
      const colours = { have: css.getPropertyValue("--progress-active").trim(), missing: css.getPropertyValue("--bg-track").trim() };
      ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
      ctx.clearRect(0, 0, width, height);
      cells.forEach((fraction, i) => {
        const state = cellState(fraction);
        ctx.globalAlpha = state === "partial" ? 0.25 + 0.5 * fraction : 1;
        ctx.fillStyle = state === "missing" ? colours.missing : colours.have;
        ctx.fillRect((i % columns) * (cell + gap), Math.floor(i / columns) * (cell + gap), cell, cell);
      });
      ctx.globalAlpha = 1;
    },
  );

  const caption = () => `${count(props.pieces.count)} × ${bytes(props.pieces.size)}, have ${count(haveCount())}`;
  return (
    <div class="pieces">
      <p class="pieces-caption num">{caption()}</p>
      <div class="pieces-map" ref={(el) => (box = el)}>
        <canvas ref={(el) => (canvas = el)} role="img" aria-label={`Piece map: ${caption()}`} />
      </div>
      <div class="availability num">
        <span>Availability</span>
        <span class="availability-track" role="meter" aria-label="Pieces seen among peers" aria-valuemin="0" aria-valuemax="100" aria-valuenow={Math.round(seenShare() * 100)}>
          <span class="availability-fill" style={{ "--fill": String(seenShare()) }} />
        </span>
        <span class="availability-value" title="Distributed copies: the rarest piece's count plus the share of pieces seen more often">
          {copies().toFixed(2)}
        </span>
      </div>
    </div>
  );
}
