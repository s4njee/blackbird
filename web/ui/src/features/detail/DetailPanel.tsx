import { Tabs } from "../../components/Tabs";
import { detailTab, live, selection, showDetailTab } from "../../lib/app";
import type { DetailTab } from "../../lib/live/protocol";
import { savePrefs } from "../../lib/prefs";
import "./detail.css";

const tabs: { id: DetailTab; label: string }[] = [
  { id: "files", label: "Files" },
  { id: "peers", label: "Peers" },
  { id: "trackers", label: "Trackers" },
  { id: "transfer", label: "Transfer" },
  { id: "pieces", label: "Pieces" },
];

/** The detail panel's frame; the tab contents arrive with E20. */
export function DetailPanel() {
  const name = () => {
    const hash = selection.focused();
    const slot = hash ? live.store.slotOf(hash) : undefined;
    live.store.rowsVersion();
    return slot === undefined ? "" : live.store.name[slot];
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
        end={<span class="detail-name" title={name()}>{name()}</span>}
      />
      <div class="detail-body" id="detail-panel" role="tabpanel" aria-labelledby={`detail-tab-${detailTab()}`}>
        <p class="detail-empty">{name() ? "Details for this tab arrive in a later update." : "Select a torrent"}</p>
      </div>
    </section>
  );
}
