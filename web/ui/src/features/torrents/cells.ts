import { currentPrefs } from "../../lib/prefs";
// How each column draws a cell. Cells are plain DOM in pooled rows: create
// builds the cell's elements once, and the returned update fills them for
// whichever torrent the row shows now.
import { progressLabel, progressState } from "../../components/Progress";
import type { LiveStore } from "../../lib/live/store";
import type { ColumnId } from "../../lib/table/columns";
import * as format from "../../lib/table/format";
import { limitProgress, seedingSeconds } from "../../lib/limits";

export type Update = (store: LiveStore, slot: number) => void;

function text(cell: HTMLElement, value: () => (store: LiveStore, slot: number) => string, title = false): Update {
  const read = value();
  return (store, slot) => {
    const next = read(store, slot);
    if (cell.textContent !== next) cell.textContent = next;
    if (title) cell.title = next;
  };
}

function setClass(el: HTMLElement, base: string, extra: string) {
  const next = extra ? `${base} ${extra}` : base;
  if (el.className !== next) el.className = next;
}

const fraction = (s: LiveStore, slot: number) => (s.size[slot] > 0 ? s.completed[slot] / s.size[slot] : 0);
const isDownloading = (s: LiveStore, slot: number) => format.downloadingStatuses.has(s.statusOf(slot));

function rateCell(cell: HTMLElement, read: (s: LiveStore, slot: number) => number, tone: string): Update {
  const base = cell.className;
  return (store, slot) => {
    const n = read(store, slot);
    const next = format.rate(n);
    if (cell.textContent !== next) cell.textContent = next;
    setClass(cell, base, n > 0 ? tone : "cell-idle");
  };
}

export const cells: Record<ColumnId, (cell: HTMLElement) => Update> = {
  name(cell) {
    const base = cell.className;
    return (store, slot) => {
      const name = store.name[slot] || store.hash[slot];
      if (cell.textContent !== name) {
        cell.textContent = name;
        cell.title = name;
      }
      const tone = format.statusTone(store.statusOf(slot));
      setClass(cell, base, tone === "error" ? "name-error" : tone === "stopped" ? "name-stopped" : "");
    };
  },
  size: (cell) => text(cell, () => (s, slot) => format.bytes(s.size[slot])),
  done(cell) {
    const bar = cell.appendChild(document.createElement("div"));
    const fill = bar.appendChild(document.createElement("span"));
    const label = cell.appendChild(document.createElement("span"));
    fill.className = "progress-fill";
    label.className = "progress-text num";
    label.setAttribute("aria-hidden", "true");
    bar.setAttribute("role", "progressbar");
    bar.setAttribute("aria-valuemin", "0");
    bar.setAttribute("aria-valuemax", "100");
    return (store, slot) => {
      const f = Math.max(0, Math.min(1, fraction(store, slot)));
      const stopped = store.statusOf(slot) === "Paused" || store.statusOf(slot) === "Queued";
      setClass(bar, "progress progress-row", `progress-${progressState(f, stopped)}`);
      fill.style.setProperty("--fill", String(f));
      const next = progressLabel(f);
      if (label.textContent !== next) label.textContent = next;
      bar.setAttribute("aria-valuenow", String(Math.round(f * 1000) / 10));
      bar.setAttribute("aria-label", `${store.name[slot]} progress`);
    };
  },
  status(cell) {
    const base = cell.className;
    return (store, slot) => {
      const status = store.statusOf(slot);
      const next = format.statusText(status, fraction(store, slot), store.messageOf(slot));
      if (cell.textContent !== next) cell.textContent = next;
      cell.title = store.messageOf(slot) || next;
      setClass(cell, base, `status-${format.statusTone(status)}`);
    };
  },
  swarm: (cell) => text(cell, () => (s, slot) => format.swarm(s.seeds[slot], s.peers[slot], s.completed[slot] >= s.size[slot] && s.size[slot] > 0)),
  down: (cell) => rateCell(cell, (s, slot) => s.down[slot], "rate-down"),
  up: (cell) => rateCell(cell, (s, slot) => s.up[slot], "rate-up"),
  eta: (cell) => text(cell, () => (s, slot) => format.eta(s.eta[slot], isDownloading(s, slot))),
  ratio(cell) {
    const base = cell.className;
    return (store, slot) => {
      const next = format.ratio(store.ratio[slot]);
      if (cell.textContent !== next) cell.textContent = next;
      setClass(cell, base, store.ratio[slot] < 2 ? "ratio-low" : "");
    };
  },
  label(cell) {
    const chip = cell.appendChild(document.createElement("span"));
    return (store, slot) => {
      const label = store.labelOf(slot);
      chip.hidden = !label;
      if (chip.textContent !== label) chip.textContent = label;
      setClass(chip, "chip", `chip-${format.labelTone(label, currentPrefs().labelColors)}`);
    };
  },
  added: (cell) => text(cell, () => (s, slot) => format.added(s.added[slot])),
  tracker: (cell) => text(cell, () => (s, slot) => s.trackerOf(slot), true),
  downloaded: (cell) => text(cell, () => (s, slot) => format.bytes(s.completed[slot])),
  uploaded: (cell) => text(cell, () => (s, slot) => format.bytes(s.uploaded[slot])),
  remaining: (cell) => text(cell, () => (s, slot) => format.bytes(Math.max(0, s.size[slot] - s.completed[slot]))),
  directory: (cell) => text(cell, () => (s, slot) => s.directoryOf(slot), true),
  finished: (cell) => text(cell, () => (s, slot) => format.added(s.finished[slot])),
  hash: (cell) => text(cell, () => (s, slot) => s.hash[slot].toLowerCase(), true),
  queue: (cell) => text(cell, () => (s, slot) => (Number.isNaN(s.queue[slot]) ? "—" : String(s.queue[slot]))),
  priority: (cell) => text(cell, () => (s, slot) => format.priority(s.priority[slot])),
  seeding: (cell) =>
    text(cell, () => (s, slot) => {
      const seconds = seedingSeconds(s, slot);
      return seconds < 0 ? "—" : format.eta(seconds, false);
    }),
  limit(cell) {
    const base = cell.className;
    return (store, slot) => {
      const progress = limitProgress(store, slot);
      const next = progress?.text ?? "—";
      if (cell.textContent !== next) cell.textContent = next;
      cell.title = progress?.title ?? "No ratio or seeding-time limit applies";
      setClass(cell, base, progress && progress.fraction >= 1 ? "cell-limit-reached" : "");
    };
  },
  tags(cell) {
    // Chips for the torrent's tags, rebuilt only when its tag list changes.
    let shown = -1;
    let colors: unknown;
    return (store, slot) => {
      const index = store.tags[slot];
      const palette = currentPrefs().tagColors;
      if (index === shown && palette === colors) return;
      shown = index;
      colors = palette;
      const tags = store.tagsOf(slot);
      cell.replaceChildren(
        ...tags.map((tag) => {
          const chip = document.createElement("span");
          chip.className = `chip chip-tag chip-${format.labelTone(tag, palette)}`;
          chip.textContent = tag;
          return chip;
        }),
      );
      cell.title = tags.join(", ");
    };
  },
};

/** Base classes for a column's cells. */
export function cellClass(id: ColumnId, align: "left" | "right"): string {
  const numeric = id !== "name" && id !== "status" && id !== "label" && id !== "tracker" && id !== "directory" && id !== "hash" && id !== "priority" && id !== "tags";
  return ["cell", align === "right" ? "cell-right" : "", numeric ? "num" : "", `cell-${id}`].filter(Boolean).join(" ");
}
