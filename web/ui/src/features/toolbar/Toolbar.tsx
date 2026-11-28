import { createMemo, createSignal } from "solid-js";
import { Button } from "../../components/Button";
import { Menu, type MenuItem } from "../../components/Menu";
import { labelMenuItems } from "../actions/labelItems";
import { act, actionsAvailable, bumpPriority, requestRecheck, requestRemove } from "../../lib/actions";
import { openDialog } from "../../lib/dialogs";
import { live, selection, view } from "../../lib/app";
import { count } from "../../lib/table/format";
import { StatusSelect } from "../sidebar/Sidebar";
import "./toolbar.css";

/** The action toolbar (frame 1a). Buttons apply to the whole selection. */
export function Toolbar() {
  const [labels, setLabels] = createSignal<{ x: number; y: number } | null>(null, { ownedWrite: true });
  const selected = createMemo(() => {
    selection.version();
    view.version();
    live.store.rowsVersion();
    return selection.count();
  });
  const off = () => selected() === 0 || !actionsAvailable();
  const labelItems = (): MenuItem[] => labelMenuItems();
  return (
    <div class="toolbar" role="toolbar" aria-label="Torrent actions">
      <StatusSelect />
      <Button compact icon="play" disabled={off()} tip="Start" shortcut="Space" onClick={() => act("start")}>Start</Button>
      <Button compact icon="pause" disabled={off()} tip="Pause" shortcut="Space" onClick={() => act("pause")}>Pause</Button>
      <Button compact icon="stop" disabled={off()} tip="Stop" onClick={() => act("stop")}>Stop</Button>
      <span class="toolbar-divider" aria-hidden="true" />
      <Button compact disabled={off()} tip="Check the data on disk" onClick={requestRecheck}>Force recheck</Button>
      <Button
        compact
        disabled={off()}
        tip="Set label"
        onClick={(e) => {
          const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
          setLabels({ x: r.left, y: r.bottom + 2 });
        }}
      >
        Set label
      </Button>
      <Button compact disabled={off()} tip="Move to another folder" onClick={() => openDialog({ kind: "move" })}>Move data</Button>
      <Button compact disabled={off()} tip="Raise priority" onClick={() => bumpPriority(1)}>Priority ↑</Button>
      <Button compact disabled={off()} tip="Lower priority" onClick={() => bumpPriority(-1)}>Priority ↓</Button>
      <Button compact variant="danger" disabled={off()} tip="Remove from rtorrent" shortcut="Del" onClick={() => requestRemove(false)}>Remove</Button>
      <span class="toolbar-readout num" aria-live="polite">
        {count(selected())} selected · {count((view.version(), view.length))} of {count((live.store.rowsVersion(), live.store.count))} shown
      </span>
      {labels() && <Menu label="Set label" x={labels()!.x} y={labels()!.y} items={labelItems()} onClose={() => setLabels(null)} />}
    </div>
  );
}
