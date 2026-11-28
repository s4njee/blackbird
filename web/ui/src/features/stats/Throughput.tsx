import { createMemo, createSignal, onSettled } from "solid-js";
import type { HistoryPoint } from "../../lib/live/protocol";
import { rate } from "../../lib/table/format";
import { geometry, indexAt, series } from "../detail/transfer/chart";

export const throughputSeconds = 3600;
const width = 1180;
const height = 220;
const clock = new Intl.DateTimeFormat(undefined, { hour: "2-digit", minute: "2-digit", second: "2-digit", hourCycle: "h23" });

export function throughputWindow(points: readonly HistoryPoint[]) {
  const end = points.at(-1)?.ts;
  return end === undefined ? null : series(points, end, throughputSeconds);
}

export function Throughput(props: { points: readonly HistoryPoint[] }) {
  const [window, setWindow] = createSignal<ReturnType<typeof throughputWindow>>(null, { ownedWrite: true });
  const [sample, setSample] = createSignal<number | null>(null, { ownedWrite: true });
  onSettled(() => {
    let previous: readonly HistoryPoint[] | undefined;
    const update = () => {
      if (previous === props.points) return;
      previous = props.points;
      setWindow(throughputWindow(previous));
    };
    update();
    const timer = setInterval(update, 1000);
    return () => clearInterval(timer);
  });
  const empty = new Float64Array(0);
  const shape = createMemo(() => geometry(window()?.down ?? empty, window()?.up ?? empty, width, height));
  const cursor = () => {
    const data = window();
    const i = sample();
    if (!data || i === null) return null;
    return {
      x: (i / (throughputSeconds - 1)) * width,
      time: clock.format((data.start + i) * 1000),
      down: rate(data.down[i]) === "—" ? "0 B/s" : rate(data.down[i]),
      up: rate(data.up[i]) === "—" ? "0 B/s" : rate(data.up[i]),
    };
  };
  const keyboard = (event: KeyboardEvent) => {
    const current = sample() ?? throughputSeconds - 1;
    const next = event.key === "ArrowLeft" ? current - 1 : event.key === "ArrowRight" ? current + 1 :
      event.key === "Home" ? 0 : event.key === "End" ? throughputSeconds - 1 : null;
    if (next === null) return;
    event.preventDefault();
    setSample(Math.max(0, Math.min(throughputSeconds - 1, next)));
  };
  return (
    <section class="stats-panel stats-throughput" aria-labelledby="throughput-heading">
      <header>
        <h2 id="throughput-heading">Throughput — last 60 min</h2>
        <span class="stats-download">▼ Download</span>
        <span class="stats-upload">▲ Upload</span>
        <span class="stats-peak num">Peak {rate(shape().peak?.value ?? 0)}</span>
      </header>
      <div class="stats-plot" role="group" aria-label="Explore throughput by second" tabindex="0"
        onKeyDown={keyboard} onBlur={() => setSample(null)}
        onPointerMove={(event) => {
          const bounds = event.currentTarget.getBoundingClientRect();
          setSample(indexAt(event.clientX - bounds.left, bounds.width, throughputSeconds));
        }}
        onPointerLeave={() => setSample(null)}>
        <svg viewBox={`0 0 ${width} ${height}`} preserveAspectRatio="none" role="img" aria-label="Download and upload rates over the last 60 minutes">
          {shape().grid.map((y) => <line class="stats-gridline" x1="0" x2={width} y1={y} y2={y} />)}
          <path class="stats-area" d={shape().downArea} />
          <path class="stats-line stats-line-down" d={shape().downLine} />
          <path class="stats-line stats-line-up" d={shape().upLine} />
          {cursor() && <line class="stats-cursor" x1={cursor()!.x} x2={cursor()!.x} y1="0" y2={height} />}
        </svg>
        {cursor() && <div class="stats-readout num" role="status">
          <time>{cursor()!.time}</time>
          <span class="stats-download">▼ {cursor()!.down}</span>
          <span class="stats-upload">▲ {cursor()!.up}</span>
        </div>}
      </div>
    </section>
  );
}
