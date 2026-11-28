import { createSignal, For } from "solid-js";

export type ToastLevel = "info" | "warn" | "error";
interface ToastEntry {
  id: number;
  level: ToastLevel;
  message: string;
  count: number;
}

const [toasts, setToasts] = createSignal<ToastEntry[]>([]);
let nextId = 0;
const visibleLimit = 4;
const lifetime = 6000;

/**
 * Shows a message. Repeats of a visible message add to its count instead
 * of stacking, so a burst of daemon events stays readable.
 */
export function toast(level: ToastLevel, message: string) {
  const id = ++nextId;
  let merged = false;
  // The updater sees writes not yet flushed, so rapid repeats merge too.
  setToasts((list) => {
    const existing = list.find((t) => t.message === message && t.level === level);
    if (existing) {
      merged = true;
      return list.map((t) => (t === existing ? { ...t, count: t.count + 1 } : t));
    }
    return [...list, { id, level, message, count: 1 }].slice(-visibleLimit);
  });
  if (!merged) setTimeout(() => dismiss(id), level === "error" ? lifetime * 2 : lifetime);
}

export function dismiss(id: number) {
  setToasts((list) => list.filter((t) => t.id !== id));
}

/** The toast stack; errors are announced assertively. */
export function Toasts() {
  return (
    <div class="toasts">
      <div class="visually-hidden" role="status" aria-live="polite">
        {toasts()
          .filter((t) => t.level !== "error")
          .map((t) => t.message)
          .join(". ")}
      </div>
      <For each={toasts()}>
        {(t) => (
          <div class={["toast", `toast-${t.level}`]} role={t.level === "error" ? "alert" : undefined}>
            <span class="toast-message">{t.message}</span>
            {t.count > 1 && <span class="toast-count num">×{t.count}</span>}
            <button type="button" class="toast-close" aria-label="Dismiss" onClick={() => dismiss(t.id)}>
              ×
            </button>
          </div>
        )}
      </For>
    </div>
  );
}

export { toasts };
