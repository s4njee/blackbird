import { createMemo, For } from "solid-js";
import type { Stats } from "../../lib/live/protocol";
import { prefs } from "../../lib/prefs";
import { bytes, labelTone } from "../../lib/table/format";
import { labelUsage, volumeUsage } from "./model";

function Meter(props: { label: string; used: number; tone: string }) {
  return (
    <div class="stats-meter" role="meter" aria-label={props.label}
      aria-valuemin="0" aria-valuemax="100" aria-valuenow={Math.round(props.used * 100)}>
      <span class={`stats-fill stats-fill-${props.tone}`} style={{ "--stats-fill": String(props.used) }} />
    </div>
  );
}

export function Storage(props: { stats: Stats }) {
  const labels = createMemo(() => labelUsage(props.stats.labels));
  return (
    <div class="stats-storage">
      <section class="stats-panel" aria-labelledby="volume-heading">
        <h2 id="volume-heading">Volumes</h2>
        {props.stats.volumes.length ? <ul class="stats-volume-list">
          <For each={props.stats.volumes} keyed={(volume) => volume.path}>
            {(volume) => {
              const usage = () => volumeUsage(volume());
              return <li>
                <div class="stats-volume-header">
                  <span title={volume().name || undefined}>{volume().path}</span>
                  <span class="num stats-storage-caption">{usage()
                    ? `${bytes(usage()!.used)} / ${bytes(usage()!.total)} · ${bytes(usage()!.free)} free`
                    : "Usage unavailable"}</span>
                </div>
                {usage() && <Meter label={`${volume().path} used`} used={usage()!.fraction} tone={usage()!.tone} />}
              </li>;
            }}
          </For>
        </ul> : <p>No volumes configured.</p>}
      </section>
      <section class="stats-panel" aria-labelledby="label-usage-heading">
        <h2 id="label-usage-heading">Space by label</h2>
        {labels().length ? <ul class="stats-label-list">
          <For each={labels()} keyed={(label) => label.label}>
            {(label) => {
              const name = () => label().label || "Unlabeled";
              const tone = () => label().label ? labelTone(label().label, prefs().labelColors) : "none";
              return <li>
                <span class={`label-swatch swatch-${tone()}`} aria-hidden="true" />
                <span class="stats-label-name" title={name()}>{name()}</span>
                <Meter label={`${name()} relative to largest label`} used={label().fraction} tone={`label-${tone()}`} />
                <span class="num stats-storage-caption">{bytes(label().bytes)}</span>
              </li>;
            }}
          </For>
        </ul> : <p>No torrent data.</p>}
      </section>
    </div>
  );
}
