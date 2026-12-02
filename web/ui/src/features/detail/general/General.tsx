import { createSignal, For, onSettled } from "solid-js";
import { Icon } from "../../../components/Icon";
import type { General } from "../../../lib/live/protocol";
import * as format from "../../../lib/table/format";
import { copyText, untilText } from "../common";
import { actionLabels, limitText, sourceText } from "../../../lib/limits";

interface Row {
  key: string;
  value: () => string;
  copy?: string;
  wrap?: boolean;
}

function when(unix: number): string {
  if (!unix) return "—";
  return new Date(unix * 1000).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });
}

/** "4d 03h" from seconds, or "—". */
function span(seconds: number): string {
  return seconds > 0 ? format.eta(seconds, false) : "—";
}

/** General tab (E30.1): everything about the torrent, in two columns as in qBittorrent. */
export function GeneralTab(props: { general: General }) {
  const [now, setNow] = createSignal(Math.floor(Date.now() / 1000), { ownedWrite: true });
  onSettled(() => {
    const tick = setInterval(() => setNow(Math.floor(Date.now() / 1000)), 1000);
    return () => clearInterval(tick);
  });
  const g = () => props.general;
  const swarm = (connected: number, swarm: number | null) => `${format.count(connected)}${swarm === null ? "" : ` (${format.count(swarm)} in swarm)`}`;
  const transfer: Row[] = [
    { key: "Time active", value: () => (g().started ? span(now() - g().started) : "—") },
    { key: "Seeding time", value: () => (g().finished ? span(now() - g().finished) : "—") },
    { key: "Downloaded", value: () => `${format.bytes(g().completed)} of ${format.bytes(g().size)}` },
    { key: "This session", value: () => format.bytes(g().downloadedSession) },
    { key: "Uploaded", value: () => format.bytes(g().uploaded) },
    { key: "Ratio", value: () => format.ratio(g().ratio) },
    { key: "Reannounce", value: () => untilText(g().nextAnnounce, now()) },
    { key: "Connections", value: () => `${format.count(g().peersConnected)}${g().peersMax ? ` (max ${format.count(g().peersMax)})` : ""}` },
    { key: "Seeds", value: () => swarm(g().seeds, g().swarmSeeds) },
    { key: "Peers", value: () => swarm(g().peers, g().swarmPeers) },
    { key: "Wasted", value: () => format.bytes(g().wasted) },
  ];
  const information: Row[] = [
    { key: "Total size", value: () => format.bytes(g().size) },
    { key: "Pieces", value: () => `${format.count(g().pieces)} × ${format.bytes(g().pieceSize)}` },
    { key: "Save path", value: () => g().directory || "—", copy: "Save path" },
    { key: "Added", value: () => when(g().added) },
    { key: "Completed", value: () => when(g().finished) },
    { key: "Created on", value: () => when(g().created) },
    { key: "Created by", value: () => (g().metadata ? g().createdBy || "—" : "Unknown") },
    { key: "Private", value: () => (g().private ? "Yes" : "No") },
    { key: "Label", value: () => g().label || "—" },
    { key: "Tags", value: () => (g().tags.length ? g().tags.join(", ") : "—") },
    { key: "Hash", value: () => g().hash.toLowerCase(), copy: "Info hash" },
    { key: "Comment", value: () => (g().metadata ? g().comment || "—" : "Unknown"), copy: "Comment", wrap: true },
  ];
  // Share limits in force, each with its level (E31.2).
  const limits = () => g().shareLimits;
  const share: Row[] = [
    { key: "Ratio limit", value: () => (limits() ? limitText("ratio", limits()!.ratio, limits()!.label) : "—") },
    { key: "Seeding limit", value: () => (limits() ? limitText("seeding", limits()!.seedingMinutes, limits()!.label) : "—") },
    { key: "Inactive limit", value: () => (limits() ? limitText("inactive", limits()!.inactiveMinutes, limits()!.label) : "—") },
    {
      key: "At the limit",
      value: () => (limits() ? `${actionLabels[limits()!.action.value]} (${sourceText(limits()!.action.from, limits()!.label)})` : "—"),
    },
    { key: "Minimum seeding", value: () => (limits()?.minimumSeedingMinutes ? span(limits()!.minimumSeedingMinutes * 60) : "None") },
  ];
  const column = (title: string, rows: Row[]) => (
    <section class="general-group" aria-label={title}>
      <h3 class="general-title">{title}</h3>
      <dl class="general-list num">
        <For each={rows}>
          {(row) => (
            <div class={["general-row", { "general-wrap": !!row.wrap }]}>
              <dt>{row.key}</dt>
              <dd title={row.wrap ? undefined : row.value()}>
                <span class="general-value">{row.value()}</span>
                {row.copy && !["—", "Unknown"].includes(row.value()) && (
                  <button type="button" class="fact-copy general-copy" aria-label={`Copy ${row.copy.toLowerCase()}`} title={`Copy ${row.copy.toLowerCase()}`} onClick={() => copyText(row.value(), row.copy!)}>
                    <Icon name="copy" size={11} />
                  </button>
                )}
              </dd>
            </div>
          )}
        </For>
      </dl>
    </section>
  );
  return (
    <div class="general">
      {column("Transfer", transfer)}
      {column("Information", information)}
      {column("Share limits", share)}
    </div>
  );
}
