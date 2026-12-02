import { Match, Switch } from "solid-js";
import { Icon } from "../../components/Icon";
import { Tabs } from "../../components/Tabs";
import { detailTab, live, selection, showDetailTab } from "../../lib/app";
import type { DetailTab, File, General, Peer, Pieces, Tracker, Transfer } from "../../lib/live/protocol";
import { savePrefs } from "../../lib/prefs";
import { Facts } from "./Facts";
import { FilesTab } from "./files/Files";
import { GeneralTab } from "./general/General";
import { PeersTab } from "./peers/Peers";
import { PiecesTab } from "./pieces/Pieces";
import { TrackersTab } from "./trackers/Trackers";
import { TransferTab } from "./transfer/Transfer";
import { WhyTab } from "./why/Why";
import "./detail.css";

const tabs: { id: DetailTab; label: string }[] = [
  { id: "general", label: "General" },
  { id: "files", label: "Files" },
  { id: "peers", label: "Peers" },
  { id: "trackers", label: "Trackers" },
  { id: "transfer", label: "Transfer" },
  { id: "pieces", label: "Pieces" },
  { id: "why", label: "Why?" },
];

/** The detail panel (frame 1a/1b, E20): the focused torrent's tabs beside its facts. */
export function DetailPanel(props: { onHide?: () => void }) {
  const hash = () => {
    const focused = selection.focused();
    live.store.rowsVersion();
    return focused && live.store.slotOf(focused) !== undefined ? focused : null;
  };
  const name = () => {
    const h = hash();
    return h ? live.store.name[live.store.slotOf(h)!] : "";
  };
  // Only the open tab's frame for the focused torrent counts; the server polls just that one.
  const data = <T,>(tab: DetailTab) => {
    const frame = live.detail();
    return frame && frame.tab === tab && frame.hash === hash() ? (frame.data as T) : null;
  };
  return (
    <section class="detail" aria-label="Torrent details">
      <Tabs
        label="Details"
        idPrefix="detail"
        tabs={tabs}
        active={detailTab()}
        onChange={(id) => {
          showDetailTab(id as DetailTab);
          savePrefs({ detailTab: id as DetailTab });
        }}
        end={
          <span class="detail-end">
            <span class="detail-name" title={name()}>{name()}</span>
            {props.onHide && (
              <button type="button" class="detail-hide" aria-label="Hide the details" title="Hide the details (Ctrl+J)" aria-keyshortcuts="Control+J" onClick={() => props.onHide!()}>
                <Icon name="chevron-down" size={12} />
              </button>
            )}
          </span>
        }
      />
      <div class="detail-body">
        <Switch fallback={<p class="detail-empty detail-overlay">Select a torrent</p>}>
          <Match when={hash()}>
            {(h) => (
              <>
                <div class="detail-content" id="detail-panel" role="tabpanel" aria-labelledby={`detail-tab-${detailTab()}`}>
                  <Switch fallback={<p class="detail-empty detail-overlay">Loading…</p>}>
                    <Match when={detailTab() === "general" && data<General>("general")}>{(general) => <GeneralTab general={general()} />}</Match>
                    <Match when={detailTab() === "files" && data<File[]>("files")}>{(files) => <FilesTab hash={h()} files={files()} />}</Match>
                    <Match when={detailTab() === "peers" && data<Peer[]>("peers")}>{(peers) => <PeersTab hash={h()} peers={peers()} />}</Match>
                    <Match when={detailTab() === "trackers" && data<Tracker[]>("trackers")}>{(trackers) => <TrackersTab hash={h()} trackers={trackers()} />}</Match>
                    <Match when={detailTab() === "transfer" && data<Transfer>("transfer")}>{(transfer) => <TransferTab hash={h()} transfer={transfer()} />}</Match>
                    <Match when={detailTab() === "pieces" && data<Pieces>("pieces")}>{(pieces) => <PiecesTab pieces={pieces()} />}</Match>
                    <Match when={detailTab() === "why"}>
                      <WhyTab hash={h()} />
                    </Match>
                  </Switch>
                </div>
                <Facts hash={h()} />
              </>
            )}
          </Match>
        </Switch>
      </div>
    </section>
  );
}
