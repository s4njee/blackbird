import { useLocation, useNavigate } from "@solidjs/router";
import { createEffect, createSignal, onSettled } from "solid-js";
import { Splitter } from "../../components/Splitter";
import { actionsAvailable } from "../../lib/actions";
import { detailTab, live, selection, view } from "../../lib/app";
import { linksIn } from "../../lib/dialogs";
import { handleKey, handlePaste } from "../../lib/keys";
import type { Filter } from "../../lib/live/protocol";
import { currentPrefs, savePrefs } from "../../lib/prefs";
import { DetailPanel } from "../detail/DetailPanel";
import { Sidebar } from "../sidebar/Sidebar";
import { StatusBar } from "../statusbar/StatusBar";
import { Toolbar } from "../toolbar/Toolbar";
import { focusFilter } from "../topbar/TopBar";
import { rowHeight, scrollOffset, Table } from "../torrents/Table";
import { ShortcutHelp } from "./ShortcutHelp";
import "./layout.css";

const defaultDetail = 288;
let savedScroll = 0;

/** The query string mirrors the filter, so a filtered view is a shareable URL. */
function filterFromQuery(search: string): Filter {
  const q = new URLSearchParams(search);
  const filter: Filter = {};
  const status = q.get("status");
  if (status && ["downloading", "seeding", "stopped", "checking", "errored"].includes(status)) filter.status = status as Filter["status"];
  if (q.has("label")) filter.label = q.get("label")!;
  if (q.has("tracker")) filter.tracker = q.get("tracker")!;
  if (q.get("failing") === "1") filter.failing = true;
  if (q.get("q")) filter.search = q.get("q")!;
  return filter;
}

function queryFromFilter(filter: Filter): string {
  const q = new URLSearchParams();
  if (filter.status && filter.status !== "all") q.set("status", filter.status);
  if (filter.label !== undefined) q.set("label", filter.label);
  if (filter.tracker !== undefined) q.set("tracker", filter.tracker);
  if (filter.failing) q.set("failing", "1");
  if (filter.search) q.set("q", filter.search);
  const text = q.toString();
  return text ? `?${text}` : "";
}

/** The filters kept in prefs: the sidebar's, not the search text. */
function sidebarFilters(filter: Filter): Filter {
  const rest = { ...filter };
  delete rest.search;
  return rest;
}

let restored = false;

/** Frame 1a: toolbar; sidebar beside table, details and status bar. */
export function Main() {
  const location = useLocation();
  const navigate = useNavigate();
  const prefs = currentPrefs();
  const [sidebar, setSidebar] = createSignal(prefs.sidebar ?? true, { ownedWrite: true });
  const [detail, setDetail] = createSignal(prefs.detailOpen === false ? 0 : (prefs.detailHeight || defaultDetail), { ownedWrite: true });
  const [help, setHelp] = createSignal(false, { ownedWrite: true });
  let work: HTMLDivElement | undefined;
  let lastOpen = prefs.detailHeight || defaultDetail;

  const maxDetail = () => Math.max(160, Math.floor((work?.clientHeight ?? 800) * 0.6));
  const toggleDetail = () => {
    const open = detail() === 0;
    if (!open) lastOpen = detail();
    setDetail(open ? lastOpen : 0);
    savePrefs({ detailOpen: open });
  };
  const toggleSidebar = () => {
    setSidebar(!sidebar());
    savePrefs({ sidebar: !sidebar() });
  };

  onSettled(() => {
    // A shared URL's filter wins; otherwise the sidebar filters saved last
    // time come back (the search box starts empty). The URL then follows.
    const fromUrl = filterFromQuery(location.search);
    if (Object.keys(fromUrl).length) view.setFilter(fromUrl);
    else if (prefs.filters && Object.keys(prefs.filters).length && !restored) view.setFilter(sidebarFilters(prefs.filters));
    restored = true;
    const keydown = (event: KeyboardEvent) =>
      handleKey(event, {
        focusFilter,
        toggleDetail,
        toggleSidebar,
        showHelp: () => setHelp(true),
        pageRows: () => Math.max(1, Math.floor((document.querySelector(".table-body")?.clientHeight ?? 300) / rowHeight) - 1),
      });
    const paste = (event: ClipboardEvent) => handlePaste(event, linksIn);
    document.addEventListener("keydown", keydown);
    document.addEventListener("paste", paste);
    return () => {
      savedScroll = scrollOffset();
      document.removeEventListener("keydown", keydown);
      document.removeEventListener("paste", paste);
    };
  });

  createEffect(
    () => view.filter(),
    (filter) => {
      const query = queryFromFilter(filter);
      if (query !== location.search) navigate(`/${query}`, { replace: true, scroll: false });
      const saved = sidebarFilters(filter);
      if (JSON.stringify(saved) !== JSON.stringify(sidebarFilters(currentPrefs().filters ?? {}))) savePrefs({ filters: saved });
    },
    { defer: true },
  );

  // The detail panel follows the most recently clicked torrent.
  createEffect(
    () => [selection.focused(), detailTab()] as const,
    ([hash, tab]) => live.focus(hash, tab),
  );

  const stale = () => !actionsAvailable();

  return (
    <div class={["main", { "main-stale": stale() }]}>
      <h1 class="visually-hidden">Torrents</h1>
      <Toolbar />
      <div class="workspace">
        {sidebar() && <Sidebar />}
        <div class="work" ref={(el) => (work = el)}>
          <Table initialColumns={prefs.columns} onScrollRestore={savedScroll} />
          {detail() > 0 && (
            <>
              <Splitter
                label="Resize the details"
                orientation="horizontal"
                value={detail()}
                min={160}
                max={maxDetail()}
                direction={-1}
                onResize={setDetail}
                onCommit={(size) => savePrefs({ detailHeight: size })}
              />
              <div class="detail-frame" style={{ height: `${detail()}px` }}>
                <DetailPanel />
              </div>
            </>
          )}
          <StatusBar />
        </div>
      </div>
      {help() && <ShortcutHelp onClose={() => setHelp(false)} />}
    </div>
  );
}
