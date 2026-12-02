// The virtualized torrent table (E17.2). Only the rows in view, plus a few
// either side, exist in the DOM; a fixed pool of row elements is moved and
// refilled as the user scrolls, and each row re-renders only when its
// torrent, the order or the selection changes.
import { loadShareLimits, shareLimitsVersion } from "../../lib/limits";
import { createEffect, createMemo, createRenderEffect, createRoot, createSignal, onSettled } from "solid-js";
import { Icon } from "../../components/Icon";
import { aria } from "../../components/aria";
import { Menu, type MenuItem } from "../../components/Menu";
import { selectionDrag } from "../../lib/actions";
import { live, selection, view } from "../../lib/app";
import { savePrefs } from "../../lib/prefs";
import { columnById, columnDefs, decodeLayout, defaultLayout, encodeLayout, shownColumns, widthOf, type ColumnId, type ColumnLayout } from "../../lib/table/columns";
import { isEmpty } from "../../lib/table/filter";
import { cellClass, cells, type Update } from "./cells";
import { TorrentMenu } from "./ContextMenu";
import { EmptyState } from "./EmptyState";

export const rowHeight = 30;
const overscan = 6;

/** The narrowest the grid can be; below it the table scrolls sideways. */
function minimum(layout: ColumnLayout, ids: ColumnId[]): number {
  return 26 + ids.reduce((sum, id) => sum + widthOf(layout, id), 0);
}

/** The CSS grid track list: checkbox, then each column; Name stretches. */
function template(layout: ColumnLayout, ids: ColumnId[]): string {
  return [
    "var(--width-table-checkbox)",
    ...ids.map((id) => (columnById.get(id)!.fluid ? `minmax(${widthOf(layout, id)}px, 1fr)` : `${widthOf(layout, id)}px`)),
  ].join(" ");
}

export function Table(props: { initialColumns?: readonly string[]; onScrollRestore?: number }) {
  let scroller: HTMLDivElement | undefined;
  let track: HTMLDivElement | undefined;
  const [first, setFirst] = createSignal(0, { ownedWrite: true });
  const [height, setHeight] = createSignal(600, { ownedWrite: true });
  const [width, setWidth] = createSignal(window.innerWidth, { ownedWrite: true });
  const [layout, setLayout] = createSignal<ColumnLayout>(decodeLayout(props.initialColumns), { ownedWrite: true });
  const [menu, setMenu] = createSignal<{ x: number; y: number; hash: string } | null>(null, { ownedWrite: true });
  const [headerMenu, setHeaderMenu] = createSignal<{ x: number; y: number } | null>(null, { ownedWrite: true });
  const shown = createMemo(() => shownColumns(layout(), width()));
  const grid = createMemo(() => template(layout(), shown()));
  const pool = createMemo(() => Math.ceil(height() / rowHeight) + overscan * 2);
  const recent = new Map<number, number>();

  const saveLayout = (next: ColumnLayout) => {
    setLayout(next);
    savePrefs({ columns: encodeLayout(next) });
  };

  // Rows added in the last 120 ms fade in.
  onSettled(() =>
    live.store.subscribe((event) => {
      if (event.type !== "delta") return;
      const now = performance.now();
      for (const slot of event.added) recent.set(slot, now);
      for (const [slot, at] of recent) if (now - at > 500) recent.delete(slot);
    }),
  );

  // The Share limit column needs the levels and torrents' own limits; keep them fresh while it shows.
  createEffect(
    () => shown().includes("limit"),
    (showing) => {
      if (!showing) return;
      void loadShareLimits(0);
      const refresh = setInterval(() => void loadShareLimits(), 60_000);
      return () => clearInterval(refresh);
    },
  );

  // Rebuild the row pool when the columns or the viewport height change.
  createEffect(
    () => [shown(), pool()] as const,
    ([ids, count]) => {
      if (!track) return;
      const parent = track;
      return createRoot((dispose) => {
        const rows: HTMLElement[] = [];
        for (let i = 0; i < count; i++) {
          const row = document.createElement("div");
          row.setAttribute("role", "row");
          row.draggable = true;
          const check = row.appendChild(document.createElement("div"));
          check.className = "cell cell-check";
          check.setAttribute("role", "gridcell");
          const box = check.appendChild(document.createElement("input"));
          box.type = "checkbox";
          box.tabIndex = -1;
          box.dataset.check = "";
          const updates: Update[] = ids.map((id) => {
            const cell = row.appendChild(document.createElement("div"));
            cell.className = cellClass(id, columnById.get(id)!.align);
            cell.setAttribute("role", "gridcell");
            return cells[id](cell);
          });
          parent.appendChild(row);
          rows.push(row);
          let shownSlot = -1;
          createRenderEffect(
            () => {
              view.version();
              selection.version();
              shareLimitsVersion();
              const index = first() + i;
              const slot = index < view.length ? view.order[index] : -1;
              if (slot >= 0) live.store.version(slot);
              return { index, slot };
            },
            ({ index, slot }) => {
              row.hidden = slot < 0;
              if (slot < 0) return;
              const moved = slot !== shownSlot;
              shownSlot = slot;
              const selected = selection.isSelected(slot);
              const added = recent.get(slot);
              row.className = [
                "row",
                index % 2 ? "row-alt" : "",
                selected ? "row-selected" : "",
                moved ? "row-moved" : "",
                added !== undefined && performance.now() - added < 120 ? "row-new" : "",
                selection.cursor === live.store.hash[slot] ? "row-cursor" : "",
              ].filter(Boolean).join(" ");
              row.style.transform = `translateY(${index * rowHeight}px)`;
              row.dataset.slot = String(slot);
              row.setAttribute("aria-rowindex", String(index + 2));
              row.setAttribute("aria-selected", aria(selected));
              box.checked = selected;
              box.setAttribute("aria-label", `Select ${live.store.name[slot]}`);
              for (const update of updates) update(live.store, slot);
              // A pooled row that now shows another torrent jumps, not animates.
              if (moved) requestAnimationFrame(() => row.classList.remove("row-moved"));
            },
          );
        }
        return () => {
          dispose();
          for (const row of rows) row.remove();
        };
      });
    },
  );

  // Tell the server which rows are on screen.
  createEffect(
    () => {
      view.version();
      return first();
    },
    (start) => {
      const ids: number[] = [];
      for (let i = start; i < Math.min(view.length, start + pool()); i++) ids.push(live.store.slotId[view.order[i]]);
      live.visible(ids);
    },
  );

  // Keep the keyboard cursor in view.
  createEffect(
    () => selection.version(),
    () => {
      const index = selection.cursorIndex();
      if (!scroller || index < 0) return;
      const top = index * rowHeight;
      if (top < scroller.scrollTop) scroller.scrollTop = top;
      else if (top + rowHeight > scroller.scrollTop + scroller.clientHeight) scroller.scrollTop = top + rowHeight - scroller.clientHeight;
    },
  );

  onSettled(() => {
    if (!scroller) return;
    const observer = new ResizeObserver(() => {
      setHeight(scroller!.clientHeight);
      setWidth(window.innerWidth);
    });
    observer.observe(scroller);
    if (props.onScrollRestore) scroller.scrollTop = props.onScrollRestore;
    return () => observer.disconnect();
  });

  const onScroll = () => setFirst(Math.max(0, Math.floor(scroller!.scrollTop / rowHeight) - overscan));

  const rowOf = (event: Event) => {
    const row = (event.target as HTMLElement).closest<HTMLElement>(".row");
    const slot = row ? Number(row.dataset.slot) : -1;
    return slot >= 0 ? live.store.hash[slot] : null;
  };

  const onClick = (event: MouseEvent) => {
    const hash = rowOf(event);
    if (!hash) return;
    const toggle = event.ctrlKey || event.metaKey || (event.target as HTMLElement).dataset.check !== undefined;
    selection.click(hash, { toggle, range: event.shiftKey });
    if ((event.target as HTMLElement).dataset.check !== undefined) event.stopPropagation();
  };

  const onContextMenu = (event: MouseEvent) => {
    const hash = rowOf(event);
    if (!hash) return;
    event.preventDefault();
    selection.contextClick(hash);
    setMenu({ x: event.clientX, y: event.clientY, hash });
  };

  // Dragging rows carries the selection, e.g. onto a sidebar label (E18.2).
  const onDragStart = (event: DragEvent) => {
    const hash = rowOf(event);
    if (!hash || !event.dataTransfer) return;
    const slot = live.store.slotOf(hash);
    if (slot === undefined || !selection.isSelected(slot)) selection.click(hash);
    const n = selection.count();
    event.dataTransfer.effectAllowed = "copy";
    event.dataTransfer.setData(selectionDrag, String(n));
    event.dataTransfer.setData("text/plain", n === 1 ? live.store.name[slot ?? live.store.slotOf(hash)!] : `${n} torrents`);
  };

  // The header box: checked when every shown row is selected, mixed when some are.
  let allBox: HTMLInputElement | undefined;
  createRenderEffect(
    () => {
      selection.version();
      view.version();
      live.store.rowsVersion();
      const n = selection.count();
      return { all: n > 0 && n >= view.length, some: n > 0 && n < view.length };
    },
    ({ all, some }) => {
      if (!allBox) return;
      allBox.checked = all;
      allBox.indeterminate = some;
    },
  );

  const sortBy = (id: ColumnId) => {
    const current = view.state.sort;
    const descending = current.column === id ? !current.descending : false;
    view.setSort({ column: id, descending });
    savePrefs({ sort: id, descending });
  };

  // Header resizing and reordering.
  const startResize = (event: PointerEvent, id: ColumnId) => {
    event.preventDefault();
    event.stopPropagation();
    const handle = event.currentTarget as HTMLElement;
    handle.setPointerCapture(event.pointerId);
    const start = event.clientX;
    const base = widthOf(layout(), id);
    const min = columnById.get(id)!.min;
    const move = (e: PointerEvent) => setLayout({ ...layout(), widths: { ...layout().widths, [id]: Math.max(min, Math.round(base + e.clientX - start)) } });
    const up = () => {
      handle.removeEventListener("pointermove", move);
      handle.removeEventListener("pointerup", up);
      saveLayout(layout());
    };
    handle.addEventListener("pointermove", move);
    handle.addEventListener("pointerup", up);
  };
  let dragging: ColumnId | null = null;
  const drop = (target: ColumnId) => {
    if (!dragging || dragging === target) return;
    const order = layout().order.filter((id) => id !== dragging);
    order.splice(order.indexOf(target), 0, dragging);
    saveLayout({ ...layout(), order });
    dragging = null;
  };

  const headerItems = (): MenuItem[] => [
    ...columnDefs
      .filter((c) => c.id !== "name")
      .map((c) => ({
        id: c.id,
        label: `${layout().order.includes(c.id) ? "✓ " : "   "}${c.label}`,
        onSelect: () => {
          const order = layout().order.includes(c.id) ? layout().order.filter((id) => id !== c.id) : [...layout().order, c.id];
          saveLayout({ ...layout(), order });
        },
      })),
    { id: "reset", label: "Reset columns", separator: true, onSelect: () => saveLayout(defaultLayout()) },
  ];

  const empty = () => {
    view.version();
    live.store.rowsVersion();
    if (!live.store.ready) return "loading" as const;
    if (live.store.count === 0) return "none" as const;
    if (view.length === 0) return isEmpty(view.filter()) ? ("none" as const) : ("filtered" as const);
    return null;
  };

  return (
    <div class="table" style={{ "--grid": grid(), "--grid-min": `${minimum(layout(), shown())}px` }}>
      <div
        class="table-body"
        ref={(el) => (scroller = el)}
        onScroll={onScroll}
        tabindex={-1}
        role="grid"
        aria-label="Torrents"
        aria-rowcount={(view.version(), view.length + 1)}
        aria-colcount={shown().length + 1}
        aria-multiselectable="true"
      >
        <div class="table-header" role="row" aria-rowindex={1} onContextMenu={(e) => (e.preventDefault(), setHeaderMenu({ x: e.clientX, y: e.clientY }))}>
          <div class="cell cell-check" role="columnheader">
            <input
              type="checkbox"
              aria-label="Select every torrent shown"
              ref={(el) => (allBox = el)}
              onClick={() => {
                if (selection.count() > 0) selection.clear();
                else selection.selectAll();
              }}
            />
          </div>
          {shown().map((id) => {
            const def = columnById.get(id)!;
            const active = () => view.sort().column === id;
            return (
              <div
                class={["header-cell", `header-${def.align}`, { "header-name": id === "name" }]}
                role="columnheader"
                aria-sort={active() ? (view.sort().descending ? "descending" : "ascending") : "none"}
                draggable="true"
                onDragStart={() => (dragging = id)}
                onDragOver={(e) => e.preventDefault()}
                onDrop={() => drop(id)}
              >
                <button type="button" class="header-sort" onClick={() => sortBy(id)} title={`Sort by ${def.label}`}>
                  <span class="header-label">{def.label}</span>
                  {active() && <Icon name={view.sort().descending ? "chevron-down" : "chevron-up"} class="header-caret" size={10} />}
                </button>
                <span class="header-resize" aria-hidden="true" onPointerDown={(e) => startResize(e, id)} />
              </div>
            );
          })}
        </div>
        <div
          class="table-track"
          role="none"
          ref={(el) => (track = el)}
          style={{ height: `${(view.version(), view.length) * rowHeight}px` }}
          onClick={onClick}
          onContextMenu={onContextMenu}
          onDragStart={onDragStart}
        />
      </div>
      {empty() && <EmptyState kind={empty()!} />}
      {menu() && <TorrentMenu x={menu()!.x} y={menu()!.y} hash={menu()!.hash} onClose={() => setMenu(null)} />}
      {headerMenu() && <Menu label="Columns" x={headerMenu()!.x} y={headerMenu()!.y} items={headerItems()} onClose={() => setHeaderMenu(null)} />}
    </div>
  );
}

/** The scroll position, kept across route changes. */
export function scrollOffset(): number {
  return document.querySelector<HTMLElement>(".table-body")?.scrollTop ?? 0;
}
