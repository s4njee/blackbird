// The torrent table's columns (frame 1a, plus optional ones) and the
// layout the user chose: which are shown, in what order, how wide.

export type ColumnId =
  | "name"
  | "size"
  | "done"
  | "status"
  | "swarm"
  | "down"
  | "up"
  | "eta"
  | "ratio"
  | "label"
  | "added"
  | "tracker"
  | "downloaded"
  | "uploaded"
  | "remaining"
  | "directory"
  | "finished"
  | "hash"
  | "queue"
  | "priority"
  | "tags"
  | "seeding"
  | "limit";

export interface ColumnDef {
  id: ColumnId;
  label: string;
  /** Default width in px; the Name column is fluid and this is its minimum. */
  width: number;
  min: number;
  align: "left" | "right";
  fluid?: boolean;
  /** Hidden until the user shows it. */
  optional?: boolean;
  /** Hidden below 900px, in this order (1 first). */
  narrow?: number;
}

// Widths follow frame 1a, except Status, Seeds/Peers, Down, Up, ETA and Added:
// The UI font's tabular figures and the IEC units ("MiB/s") need more room
// than the design's "MB/s" sample text.
export const columnDefs: readonly ColumnDef[] = [
  { id: "name", label: "Name", width: 240, min: 160, align: "left", fluid: true },
  { id: "size", label: "Size", width: 74, min: 56, align: "right" },
  { id: "done", label: "Done", width: 120, min: 96, align: "left" },
  { id: "status", label: "Status", width: 108, min: 72, align: "left" },
  { id: "swarm", label: "Seeds/Peers", width: 112, min: 64, align: "right" },
  { id: "down", label: "Down", width: 88, min: 60, align: "right" },
  { id: "up", label: "Up", width: 88, min: 60, align: "right" },
  { id: "eta", label: "ETA", width: 74, min: 48, align: "right" },
  { id: "ratio", label: "Ratio", width: 54, min: 44, align: "right", narrow: 3 },
  { id: "label", label: "Label", width: 88, min: 56, align: "left" },
  { id: "added", label: "Added", width: 100, min: 64, align: "right", narrow: 2 },
  { id: "tracker", label: "Tracker", width: 120, min: 72, align: "left", narrow: 1 },
  { id: "downloaded", label: "Downloaded", width: 84, min: 60, align: "right", optional: true },
  { id: "uploaded", label: "Uploaded", width: 84, min: 60, align: "right", optional: true },
  { id: "remaining", label: "Remaining", width: 84, min: 60, align: "right", optional: true },
  { id: "directory", label: "Save path", width: 180, min: 80, align: "left", optional: true },
  { id: "finished", label: "Completed on", width: 96, min: 64, align: "right", optional: true },
  { id: "hash", label: "Info hash", width: 140, min: 80, align: "left", optional: true },
  { id: "queue", label: "Queue #", width: 64, min: 44, align: "right", optional: true },
  { id: "priority", label: "Priority", width: 72, min: 56, align: "left", optional: true },
  { id: "tags", label: "Tags", width: 150, min: 72, align: "left", optional: true },
  { id: "seeding", label: "Seeding time", width: 92, min: 60, align: "right", optional: true },
  { id: "limit", label: "Share limit", width: 84, min: 56, align: "right", optional: true },
];

export const columnById = new Map(columnDefs.map((c) => [c.id, c]));

export interface ColumnLayout {
  order: ColumnId[];
  widths: Partial<Record<ColumnId, number>>;
}

export function defaultLayout(): ColumnLayout {
  return { order: columnDefs.filter((c) => !c.optional).map((c) => c.id), widths: {} };
}

/** Prefs store columns as ["name", "size:90", …]: shown columns in order, with any custom width. */
export function encodeLayout(layout: ColumnLayout): string[] {
  return layout.order.map((id) => (layout.widths[id] ? `${id}:${layout.widths[id]}` : id));
}

export function decodeLayout(saved: readonly string[] | undefined): ColumnLayout {
  if (!saved?.length) return defaultLayout();
  const layout: ColumnLayout = { order: [], widths: {} };
  for (const entry of saved) {
    const [id, width] = entry.split(":") as [ColumnId, string | undefined];
    const def = columnById.get(id);
    if (!def || layout.order.includes(id)) continue;
    layout.order.push(id);
    const px = Number(width);
    if (width && Number.isFinite(px)) layout.widths[id] = Math.max(def.min, Math.round(px));
  }
  if (!layout.order.includes("name")) layout.order.unshift("name");
  return layout;
}

export function widthOf(layout: ColumnLayout, id: ColumnId): number {
  const def = columnById.get(id)!;
  return layout.widths[id] ?? def.width;
}

/** The columns to draw at a viewport width: below 900px Tracker, Added and Ratio go, in that order. */
export function shownColumns(layout: ColumnLayout, viewport: number): ColumnId[] {
  if (viewport >= 900) return layout.order;
  const drop = viewport < 760 ? 3 : viewport < 830 ? 2 : 1;
  return layout.order.filter((id) => {
    const narrow = columnById.get(id)?.narrow;
    return !narrow || narrow > drop;
  });
}
