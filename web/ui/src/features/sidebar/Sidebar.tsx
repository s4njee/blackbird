import type { JSX } from "@solidjs/web";
import { createMemo, createSignal, For } from "solid-js";
import { aria } from "../../components/aria";
import { Checkbox, Select } from "../../components/Field";
import { act, actionsAvailable, selectionDrag } from "../../lib/actions";
import { live, view } from "../../lib/app";
import { bit } from "../../lib/live/store";
import type { Filter } from "../../lib/live/protocol";
import { prefs, savePrefs } from "../../lib/prefs";
import { countFacets, facetedLimit, labelEntries, tagEntries, trackerEntries } from "../../lib/table/facets";
import type { StatusGroup } from "../../lib/table/filter";
import { count, labelTone } from "../../lib/table/format";
import { DiskFooter } from "./DiskFooter";
import "./sidebar.css";

// Blackbird's order; Completed, Active, Inactive, Queued and Stalled
// overlap the others (docs/spec/status.md).
const groups: { id: StatusGroup; label: string }[] = [
  { id: "all", label: "All" },
  { id: "downloading", label: "Downloading" },
  { id: "seeding", label: "Seeding" },
  { id: "completed", label: "Completed" },
  { id: "active", label: "Active" },
  { id: "inactive", label: "Inactive" },
  { id: "stopped", label: "Stopped" },
  { id: "queued", label: "Queued" },
  { id: "stalled", label: "Stalled" },
  { id: "checking", label: "Checking" },
  { id: "errored", label: "Error" },
];

// Active and Inactive count by rate, which every delta can change; the
// table's own version only moves for its filter's columns.
const [rateTick, setRateTick] = createSignal(0, { ownedWrite: true });
let watchingRates = false;
function watchRates() {
  if (watchingRates) return;
  watchingRates = true;
  live.store.subscribe((event) => {
    if (event.type !== "delta") return;
    for (const mask of event.changed.values()) {
      if (mask & (bit.down | bit.up)) {
        setRateTick((n) => n + 1);
        return;
      }
    }
  });
}

/** Faceting is on unless the user turned it off for a very large session. */
export function faceted(): boolean {
  return prefs().facetedCounts !== false || live.store.count <= facetedLimit;
}

/** Sidebar counts, recounted when rows, their filter columns or the filter change. */
function useFacets() {
  watchRates();
  return createMemo(() => {
    view.version();
    live.store.rowsVersion();
    rateTick();
    return countFacets(live.store, view.filter(), faceted());
  });
}

function setFilter(change: Partial<Filter>) {
  const next: Filter = { ...view.state.filter, ...change };
  for (const key of Object.keys(change) as (keyof Filter)[]) if (change[key] === undefined) delete next[key];
  view.setFilter(next);
}

/** One selection per group; clicking the active item clears it. */
const chooseStatus = (id: StatusGroup) => setFilter({ status: id === "all" || view.state.filter.status === id ? undefined : id });
const chooseLabel = (label: string) => setFilter({ label: view.state.filter.label === label ? undefined : label });
const chooseTag = (tag: string) => setFilter({ tag: view.state.filter.tag === tag ? undefined : tag });
const chooseTracker = (tracker: string) => setFilter({ tracker: view.state.filter.tracker === tracker ? undefined : tracker, failing: undefined });
const chooseFailing = () => setFilter({ failing: view.state.filter.failing ? undefined : true, tracker: undefined });

const sum = (counts: Map<string, number>) => {
  let n = 0;
  for (const value of counts.values()) n += value;
  return n;
};

function Item(props: {
  active: boolean;
  label: string;
  count: number;
  title?: string;
  marker?: JSX.Element;
  onSelect: () => void;
  onDropSelection?: () => void;
}) {
  const [over, setOver] = createSignal(false, { ownedWrite: true });
  const accepts = (e: DragEvent) => !!props.onDropSelection && !!e.dataTransfer?.types.includes(selectionDrag);
  return (
    <li>
      <button
        type="button"
        class={["sidebar-item", { "sidebar-item-active": props.active, "sidebar-item-drop": over() }]}
        aria-pressed={aria(props.active)}
        title={props.title}
        onClick={() => props.onSelect()}
        onDragOver={(e) => {
          if (!accepts(e)) return;
          e.preventDefault();
          e.dataTransfer!.dropEffect = "copy";
          setOver(true);
        }}
        onDragLeave={() => setOver(false)}
        onDrop={(e) => {
          setOver(false);
          if (!accepts(e)) return;
          e.preventDefault();
          props.onDropSelection!();
        }}
      >
        {props.marker}
        <span class="sidebar-label">{props.label}</span>
        <span class="sidebar-count num">{count(props.count)}</span>
      </button>
    </li>
  );
}

/** The sidebar (frame 1a): status, labels and trackers, then the disk footer. */
export function Sidebar() {
  const facets = useFacets();
  const filter = () => view.filter();
  const labels = () => labelEntries(facets(), filter().label);
  const trackers = () => trackerEntries(facets(), filter().tracker);
  const tags = () => tagEntries(facets(), filter().tag);
  const dropTag = (tag: string) => {
    if (actionsAvailable()) void act("add_tags", { tags: [tag] });
  };
  const dropLabel = (label: string) => {
    if (actionsAvailable()) void act("set_label", { label });
  };
  return (
    <nav class="sidebar" aria-label="Filters">
      <div class="sidebar-scroll">
        <h2 class="sidebar-caption">Status</h2>
        <ul class="sidebar-list" aria-label="Status">
          {groups.map((g) => (
            <Item
              active={(filter().status ?? "all") === g.id}
              label={g.label}
              count={facets().status[g.id]}
              onSelect={() => chooseStatus(g.id)}
            />
          ))}
        </ul>
        {labels().length > 0 && (
          <>
            <hr class="sidebar-divider" />
            <h2 class="sidebar-caption">Labels</h2>
            <ul class="sidebar-list" aria-label="Labels">
              <Item active={filter().label === undefined} label="All" count={sum(facets().labels)} onSelect={() => setFilter({ label: undefined })} />
              <For each={labels()} keyed={(entry) => entry[0]}>
                {(entry) => (
                  <Item
                    active={filter().label === entry()[0]}
                    label={entry()[0] || "unlabeled"}
                    count={entry()[1]}
                    title={entry()[0] ? `${entry()[0]} — drop torrents here to label them` : "No label — drop torrents here to clear their label"}
                    marker={<span class={["label-swatch", entry()[0] ? `swatch-${labelTone(entry()[0], prefs().labelColors)}` : "swatch-none"]} aria-hidden="true" />}
                    onSelect={() => chooseLabel(entry()[0])}
                    onDropSelection={() => dropLabel(entry()[0])}
                  />
                )}
              </For>
            </ul>
          </>
        )}
        {tags().length > 0 && (
          <>
            <hr class="sidebar-divider" />
            <h2 class="sidebar-caption">Tags</h2>
            <ul class="sidebar-list" aria-label="Tags">
              <Item active={filter().tag === undefined} label="All" count={facets().tagTotal} onSelect={() => setFilter({ tag: undefined })} />
              <For each={tags()} keyed={(entry) => entry[0]}>
                {(entry) => (
                  <Item
                    active={filter().tag === entry()[0]}
                    label={entry()[0]}
                    count={entry()[1]}
                    title={`${entry()[0]} — drop torrents here to tag them`}
                    marker={<span class={["label-swatch", "tag-swatch", `swatch-${labelTone(entry()[0], prefs().tagColors)}`]} aria-hidden="true" />}
                    onSelect={() => chooseTag(entry()[0])}
                    onDropSelection={() => dropTag(entry()[0])}
                  />
                )}
              </For>
            </ul>
          </>
        )}
        {(trackers().length > 0 || facets().failing > 0) && (
          <>
            <hr class="sidebar-divider" />
            <h2 class="sidebar-caption">Trackers</h2>
            <ul class="sidebar-list" aria-label="Trackers">
              <Item
                active={filter().tracker === undefined && !filter().failing}
                label="All"
                count={sum(facets().trackers)}
                onSelect={() => setFilter({ tracker: undefined, failing: undefined })}
              />
              {(facets().failing > 0 || !!filter().failing) && (
                <Item
                  active={!!filter().failing}
                  label="All trackers failing"
                  count={facets().failing}
                  marker={<span class="status-dot dot-error" aria-hidden="true" />}
                  onSelect={chooseFailing}
                />
              )}
              <For each={trackers()} keyed={(entry) => entry[0]}>
                {(entry) => (
                  <Item
                    active={filter().tracker === entry()[0]}
                    label={entry()[0]}
                    count={entry()[1]}
                    title={entry()[0]}
                    onSelect={() => chooseTracker(entry()[0])}
                  />
                )}
              </For>
            </ul>
          </>
        )}
        {(live.store.rowsVersion(), live.store.count > facetedLimit) && (
          <div class="sidebar-option">
            <Checkbox
              label="Faceted counts"
              checked={prefs().facetedCounts !== false}
              onChange={(on) => savePrefs({ facetedCounts: on })}
            />
          </div>
        )}
      </div>
      <DiskFooter />
    </nav>
  );
}

/** The status filter as a dropdown, for windows too narrow for the sidebar. */
export function StatusSelect() {
  const facets = useFacets();
  return (
    <div class="status-select">
      <Select
        label="Status"
        hideLabel
        value={view.filter().status ?? "all"}
        options={groups.map((g) => ({ value: g.id, label: `${g.label} (${count(facets().status[g.id])})` }))}
        onChange={(v) => setFilter({ status: v === "all" ? undefined : (v as StatusGroup) })}
      />
    </div>
  );
}

export function toggleSidebar(open: boolean) {
  savePrefs({ sidebar: open });
}
