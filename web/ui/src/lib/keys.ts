// Main-window shortcuts (E16.7). They never fire while typing in a field
// or while a dialog or menu has the keyboard.
import { act, actionsAvailable } from "./actions";
import { live, selection, view } from "./app";

export interface KeyHandlers {
  focusFilter: () => void;
  toggleDetail: () => void;
  toggleSidebar: () => void;
  showHelp: () => void;
  pageRows: () => number;
}

function typing(target: EventTarget | null): boolean {
  const el = target as HTMLElement | null;
  if (!el) return false;
  return el.isContentEditable || ["INPUT", "SELECT", "TEXTAREA"].includes(el.tagName);
}

function busy(): boolean {
  return !!document.querySelector(".modal-backdrop, .menu, .popover");
}

/** Start the selection if any of it is stopped or paused, otherwise pause it. */
function startOrPause() {
  const store = live.store;
  const anyIdle = selection.selectedHashes().some((hash) => {
    const slot = store.slotOf(hash);
    const status = slot === undefined ? "" : store.statusOf(slot);
    return status === "Paused" || status === "Queued" || status === "Completed";
  });
  void act(anyIdle ? "start" : "pause");
}

export function handleKey(event: KeyboardEvent, handlers: KeyHandlers): boolean {
  if (event.defaultPrevented || typing(event.target) || busy()) return false;
  const mod = event.ctrlKey || event.metaKey;
  const key = event.key;
  if (mod && key.toLowerCase() === "a") selection.selectAll();
  else if (mod && key.toLowerCase() === "j") handlers.toggleDetail();
  else if (mod && key.toLowerCase() === "b") handlers.toggleSidebar();
  else if (mod) return false;
  else if (key === "/") handlers.focusFilter();
  else if (key === "?") handlers.showHelp();
  else if (key === "Escape") selection.clear();
  else if (key === "ArrowDown") selection.move(1, event.shiftKey);
  else if (key === "ArrowUp") selection.move(-1, event.shiftKey);
  else if (key === "PageDown") selection.move(handlers.pageRows(), event.shiftKey);
  else if (key === "PageUp") selection.move(-handlers.pageRows(), event.shiftKey);
  else if (key === "Home") selection.move(-view.length, event.shiftKey);
  else if (key === "End") selection.move(view.length, event.shiftKey);
  else if (key === " " && !selection.isEmpty() && actionsAvailable()) startOrPause();
  else return false;
  event.preventDefault();
  return true;
}
