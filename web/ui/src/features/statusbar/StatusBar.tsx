import { createMemo } from "solid-js";
import { A } from "../../lib/links";
import { live, view } from "../../lib/app";
import { groupOf } from "../../lib/table/filter";
import { count, ratio } from "../../lib/table/format";
import { PortState } from "./PortState";
import "./statusbar.css";

function uptime(seconds: number): string {
  const days = Math.floor(seconds / 86400);
  const hours = Math.floor((seconds % 86400) / 3600);
  return days ? `${days}d ${String(hours).padStart(2, "0")}h` : `${hours}h ${String(Math.floor((seconds % 3600) / 60)).padStart(2, "0")}m`;
}

/** The status bar (frame 1a). The dot is the live connection to rtorrent. */
export function StatusBar() {
  const totals = createMemo(() => {
    view.version();
    live.store.rowsVersion();
    let seeding = 0;
    let downloading = 0;
    for (const slot of live.store.slots()) {
      const group = groupOf(live.store.statusOf(slot));
      if (group === "seeding") seeding++;
      else if (group === "downloading") downloading++;
    }
    return { all: live.store.count, seeding, downloading };
  });
  const connected = () => live.server() === "open" && live.global()?.connected !== false;
  const daemon = () => live.hello()?.daemon;
  return (
    <footer class="statusbar num">
      <span class="statusbar-item">
        <span class={["conn-dot", { "conn-down": !connected() }]} role="img" aria-label={connected() ? "Connected to rtorrent" : "Not connected to rtorrent"} />
        {daemon() ? `rtorrent ${daemon()!.version} / libtorrent ${daemon()!.libtorrent}` : "rtorrent not connected"}
      </span>
      <span class="statusbar-item">
        {count(totals().all)} torrents · {count(totals().seeding)} seeding · {count(totals().downloading)} downloading
      </span>
      {live.global()?.dhtNodes != null && <span class="statusbar-item">DHT {count(live.global()!.dhtNodes!)} nodes</span>}
      {live.global()?.port != null && (
        <span class="statusbar-item">
          Port {live.global()!.port} <PortState status={live.global()!.portStatus} />
        </span>
      )}
      <span class="statusbar-spacer" />
      {live.global() && (
        <span class="statusbar-item">
          Session ratio {live.global()!.downloaded > 0 ? ratio(live.global()!.uploaded / live.global()!.downloaded) : "—"}
        </span>
      )}
      {live.global()?.uptime != null && <span class="statusbar-item">Uptime {uptime(live.global()!.uptime!)}</span>}
      <A class="statusbar-link" href="/stats">Statistics</A>
    </footer>
  );
}

/**
 * The persistent bar above the toolbar when the live data can't be trusted:
 * the server itself is unreachable, or the server can't reach rtorrent.
 */
export function ConnectionBanner() {
  const problem = () => {
    if (live.server() === "retrying") return "Lost connection to the server — retrying…";
    if (live.global()?.connected === false) return "Lost connection to rTorrent — retrying…";
    return null;
  };
  // The condition lives in JSX: a component body runs only once.
  return (
    <>
      {problem() && (
        <div class="banner" role="alert">
          {problem()}
        </div>
      )}
    </>
  );
}
