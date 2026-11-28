import { createMemo } from "solid-js";
import { Select } from "../../components/Field";
import { live, view } from "../../lib/app";
import { savePrefs } from "../../lib/prefs";
import { groupOf, type StatusGroup } from "../../lib/table/filter";
import { count } from "../../lib/table/format";
import "./sidebar.css";

const groups: { id: StatusGroup; label: string; tone: string }[] = [
  { id: "all", label: "All", tone: "all" },
  { id: "downloading", label: "Downloading", tone: "active" },
  { id: "seeding", label: "Seeding", tone: "complete" },
  { id: "stopped", label: "Stopped", tone: "stopped" },
  { id: "checking", label: "Checking", tone: "active" },
  { id: "errored", label: "Errored", tone: "error" },
];

/** Torrents per status group, recounted when rows or statuses change. */
function useCounts() {
  return createMemo(() => {
    view.version();
    live.store.rowsVersion();
    const counts: Record<string, number> = { all: 0, downloading: 0, seeding: 0, stopped: 0, checking: 0, errored: 0 };
    for (const slot of live.store.slots()) {
      counts.all++;
      counts[groupOf(live.store.statusOf(slot))]++;
    }
    return counts;
  });
}

const choose = (id: StatusGroup) => {
  view.setFilter({ ...view.state.filter, status: id === "all" ? undefined : id });
};

/** The sidebar (frame 1a). Status filters now; labels and trackers come with E18. */
export function Sidebar() {
  const counts = useCounts();
  const active = () => view.filter().status ?? "all";
  return (
    <nav class="sidebar" aria-label="Filters">
      <h2 class="sidebar-caption">Status</h2>
      <ul class="sidebar-list">
        {groups.map((g) => (
          <li>
            <button type="button" class={["sidebar-item", { "sidebar-item-active": active() === g.id }]} aria-pressed={active() === g.id ? "true" : "false"} onClick={() => choose(g.id)}>
              <span class={["status-dot", `dot-${g.tone}`]} aria-hidden="true" />
              <span class="sidebar-label">{g.label}</span>
              <span class="sidebar-count num">{count(counts()[g.id])}</span>
            </button>
          </li>
        ))}
      </ul>
    </nav>
  );
}

/** The status filter as a dropdown, for windows too narrow for the sidebar. */
export function StatusSelect() {
  const counts = useCounts();
  return (
    <div class="status-select">
      <Select
        label="Status"
        hideLabel
        value={view.filter().status ?? "all"}
        options={groups.map((g) => ({ value: g.id, label: `${g.label} (${count(counts()[g.id])})` }))}
        onChange={(v) => choose(v as StatusGroup)}
      />
    </div>
  );
}

export function toggleSidebar(open: boolean) {
  savePrefs({ sidebar: open });
}
