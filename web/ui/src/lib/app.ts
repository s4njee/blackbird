// The signed-in console's state. It outlives route changes: the live
// connection, the table's view and the selection are created once.
import { savedAccent, setAccent } from "./accent";
import { createSignal } from "solid-js";
import { Live } from "./live/connection";
import type { DetailTab } from "./live/protocol";
import { Selection } from "./table/selection";
import { TorrentView, defaultSort, type Sort } from "./table/view";
import { columnById, type ColumnId } from "./table/columns";
import { currentPrefs, loadPrefs } from "./prefs";

let signedOut: () => void = () => undefined;

export const live = new Live({ onSignedOut: () => signedOut() });
export const view = new TorrentView(live.store);
export const selection = new Selection(view);

const [detailTab, setDetailTab] = createSignal<DetailTab>("general", { ownedWrite: true });
export { detailTab };

export function showDetailTab(tab: DetailTab) {
  setDetailTab(tab);
  live.focus(selection.focused(), tab);
}

let started = false;

/** Starts the console once per sign-in. */
export async function startConsole(onSignedOut: () => void) {
  signedOut = () => {
    started = false;
    onSignedOut();
  };
  if (started) return;
  started = true;
  const prefs = await loadPrefs();
  setAccent(savedAccent(prefs.accent));
  const column = prefs.sort as ColumnId | undefined;
  if (column && columnById.has(column)) {
    const sort: Sort = { column, descending: prefs.descending ?? defaultSort.descending };
    view.setSort(sort);
  }
  if (prefs.detailTab) setDetailTab(prefs.detailTab as DetailTab);
  live.start();
}

export function stopConsole() {
  started = false;
  live.stop();
}

export { currentPrefs };
