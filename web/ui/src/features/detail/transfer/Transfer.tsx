import { createMemo, createSignal, onSettled } from "solid-js";
import { api } from "../../../lib/api";
import type { Tracker, Transfer } from "../../../lib/live/protocol";
import * as format from "../../../lib/table/format";
import { untilText } from "../common";
import { chartSeconds, geometry, indexAt, series } from "./chart";

const chartHeight = 120;

function clock(unix: number): string {
  const d = new Date(unix * 1000);
  return [d.getHours(), d.getMinutes(), d.getSeconds()].map((n) => String(n).padStart(2, "0")).join(":");
}

/** The best scrape among the trackers and the next announce, for the swarm and reannounce facts. */
export function swarmOf(trackers: readonly Tracker[]) {
  let seeds: number | null = null;
  let peers: number | null = null;
  let next: number | null = null;
  for (const t of trackers) {
    if (t.url.startsWith("[") || !t.enabled) continue;
    if (t.seeds !== null) seeds = Math.max(seeds ?? 0, t.seeds);
    if (t.peers !== null) peers = Math.max(peers ?? 0, t.peers);
    if (t.nextAnnounce) next = next === null ? t.nextAnnounce : Math.min(next, t.nextAnnounce);
  }
  return { seeds, peers, next };
}

/** Transfer tab (E20.5): five minutes of rates and the transfer facts. */
export function TransferTab(props: { hash: string; transfer: Transfer }) {
  const [width, setWidth] = createSignal(600, { ownedWrite: true });
  const [hover, setHover] = createSignal<number | null>(null, { ownedWrite: true });
  const [trackers, setTrackers] = createSignal<Tracker[]>([], { ownedWrite: true });
  const [now, setNow] = createSignal(Math.floor(Date.now() / 1000), { ownedWrite: true });
  let box: HTMLDivElement | undefined;

  onSettled(() => {
    const observer = new ResizeObserver(() => box && setWidth(Math.max(120, box.clientWidth)));
    if (box) observer.observe(box);
    // Swarm sizes and the next announce come from the trackers, every 15 s.
    const hash = props.hash;
    const load = () => api<Tracker[]>(`torrents/${hash}/trackers`).then(setTrackers).catch(() => undefined);
    void load();
    const slow = setInterval(load, 15_000);
    const tick = setInterval(() => setNow(Math.floor(Date.now() / 1000)), 1000);
    return () => {
      observer.disconnect();
      clearInterval(slow);
      clearInterval(tick);
    };
  });

  const data = createMemo(() => series(props.transfer.history, now()));
  const shape = createMemo(() => geometry(data().down, data().up, width(), chartHeight));
  const readout = () => {
    const i = hover();
    if (i === null) return null;
    return { x: (i / (chartSeconds - 1)) * width(), time: clock(data().start + i), down: data().down[i], up: data().up[i] };
  };
  const swarm = () => swarmOf(trackers());
  const t = () => props.transfer;
  const active = () => (t().started > 0 ? Math.max(0, now() - t().started) : 0);
  const average = (bytes: number) => (active() > 0 ? format.rate(bytes / active()) : "—");
  const facts = (): [string, string][] => [
    ["Downloaded", format.bytes(t().downloaded)],
    ["Uploaded", format.bytes(t().uploaded)],
    ["Wasted", format.bytes(t().wasted)],
    ["Ratio", format.ratio(t().ratio)],
    ["Average down", average(t().downloaded)],
    ["Average up", average(t().uploaded)],
    ["Connections", `${format.count(t().peersConnected)}${t().peersMax ? ` (max ${format.count(t().peersMax)})` : ""}`],
    [
      "Seeds / peers",
      `${format.count(t().seeds)}${swarm().seeds !== null ? ` (${format.count(swarm().seeds!)})` : ""} / ${format.count(t().peers)}${swarm().peers !== null ? ` (${format.count(swarm().peers!)})` : ""}`,
    ],
    ["Time active", t().started > 0 ? format.eta(active(), false) : "—"],
    ["ETA", format.eta(t().eta ?? NaN, t().done < t().size)],
    ["Reannounce", untilText(swarm().next, now())],
  ];

  return (
    <div class="transfer">
      <div
        class="chart"
        ref={(el) => (box = el)}
        onPointerMove={(e) => setHover(indexAt(e.clientX - e.currentTarget.getBoundingClientRect().left, width()))}
        onPointerLeave={() => setHover(null)}
      >
        <svg class="chart-svg" width={width()} height={chartHeight} viewBox={`0 0 ${width()} ${chartHeight}`} role="img" aria-label={`Download and upload over the last 5 minutes; peak ${format.rate(shape().peak?.value ?? 0)}`}>
          {shape().grid.map((y) => (
            <line class="chart-grid" x1="0" x2={width()} y1={y} y2={y} />
          ))}
          <path class="chart-area" d={shape().downArea} />
          <path class="chart-down" d={shape().downLine} />
          <path class="chart-up" d={shape().upLine} />
          {readout() && <line class="chart-cursor" x1={readout()!.x} x2={readout()!.x} y1="0" y2={chartHeight} />}
        </svg>
        <span class="chart-max num">{format.rate(shape().max)}</span>
        {shape().peak && <span class="chart-peak num">peak {format.rate(shape().peak!.value)}</span>}
        {readout() && (
          <span class="chart-readout num" role="status">
            {readout()!.time} <span class="rate-down">▼ {format.rate(readout()!.down)}</span> <span class="rate-up">▲ {format.rate(readout()!.up)}</span>
          </span>
        )}
      </div>
      <dl class="transfer-facts num">
        {facts().map(([key, value]) => (
          <div class="fact">
            <dt>{key}</dt>
            <dd>{value}</dd>
          </div>
        ))}
      </dl>
    </div>
  );
}
