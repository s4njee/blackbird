// Shared pieces of the detail tabs: a virtual row window, copying text,
// and the focused torrent's slot.
import { createMemo, createSignal, onSettled, type Accessor } from "solid-js";
import { toast } from "../../components/Toast";
import { live } from "../../lib/app";

/** Rows in view (plus a margin) for a list of fixed-height rows. */
export function createWindow(rowHeight: number, count: Accessor<number>) {
  const [top, setTop] = createSignal(0, { ownedWrite: true });
  const [height, setHeight] = createSignal(240, { ownedWrite: true });
  let el: HTMLElement | undefined;
  const range = createMemo(() => {
    const first = Math.max(0, Math.floor(top() / rowHeight) - 4);
    const last = Math.min(count(), Math.ceil((top() + height()) / rowHeight) + 4);
    return { first, last: Math.max(first, last) };
  });
  onSettled(() => {
    if (!el) return;
    const target = el;
    const observer = new ResizeObserver(() => setHeight(target.clientHeight));
    observer.observe(target);
    return () => observer.disconnect();
  });
  return {
    range,
    ref: (node: HTMLElement) => (el = node),
    onScroll: (event: Event) => setTop((event.currentTarget as HTMLElement).scrollTop),
    /** Scrolls a row into view. */
    reveal(index: number) {
      if (!el) return;
      const y = index * rowHeight;
      const header = rowHeight; // the sticky header row
      if (y < el.scrollTop) el.scrollTop = y;
      else if (y + rowHeight + header > el.scrollTop + el.clientHeight) el.scrollTop = y + rowHeight + header - el.clientHeight;
    },
  };
}

export async function copyText(text: string, what: string) {
  try {
    await navigator.clipboard.writeText(text);
    toast("info", `${what} copied`);
  } catch {
    toast("error", `Couldn't copy the ${what.toLowerCase()}.`);
  }
}

/** The focused torrent's store slot, tracking row changes. */
export function slotOf(hash: string): number | undefined {
  live.store.rowsVersion();
  const slot = live.store.slotOf(hash);
  if (slot !== undefined) live.store.version(slot);
  return slot;
}

/** "in 4m 12s" from a Unix time, or "—". */
export function untilText(unix: number | null | undefined, now = Date.now() / 1000): string {
  if (!unix) return "—";
  const left = Math.round(unix - now);
  if (left <= 0) return "now";
  const m = Math.floor(left / 60);
  const s = left % 60;
  return m >= 60 ? `in ${Math.floor(m / 60)}h ${String(m % 60).padStart(2, "0")}m` : m ? `in ${m}m ${String(s).padStart(2, "0")}s` : `in ${s}s`;
}
