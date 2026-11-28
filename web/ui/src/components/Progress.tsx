export type ProgressState = "active" | "complete" | "stopped";

/** The design's progress rule: blue below 100%, green at 100%, grey when stopped and incomplete. */
export function progressState(fraction: number, stopped: boolean): ProgressState {
  if (fraction >= 1) return "complete";
  return stopped ? "stopped" : "active";
}

export function progressLabel(fraction: number): string {
  return fraction >= 1 ? "100%" : `${(Math.floor(fraction * 1000) / 10).toFixed(1)}%`;
}

export function ProgressBar(props: {
  fraction: number;
  /** Accessible name, e.g. the torrent's name. */
  name?: string;
  stopped?: boolean;
  label?: boolean;
  size?: "row" | "detail" | "peer";
}) {
  const fraction = () => Math.max(0, Math.min(1, props.fraction));
  return (
    <div
      class={[
        "progress",
        `progress-${props.size ?? "row"}`,
        `progress-${progressState(fraction(), !!props.stopped)}`,
        // The centred label sits on the fill from half way, so it turns dark there.
        { "progress-over": fraction() >= 0.5 && progressState(fraction(), !!props.stopped) !== "stopped" },
      ]}
      role="progressbar"
      aria-label={props.name ?? "Progress"}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={Math.round(fraction() * 1000) / 10}
    >
      <span class="progress-fill" style={{ "--fill": String(fraction()) }} />
      {props.label !== false && <span class="progress-label num">{progressLabel(fraction())}</span>}
    </div>
  );
}
