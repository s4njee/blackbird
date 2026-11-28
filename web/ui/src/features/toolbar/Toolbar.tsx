import { createMemo, createSignal } from "solid-js";
import { Button } from "../../components/Button";
import { Menu, type MenuItem } from "../../components/Menu";
import { act, actionsAvailable, bumpPriority } from "../../lib/actions";
import { live, selection, view } from "../../lib/app";
import { count } from "../../lib/table/format";
import { knownLabels } from "../torrents/ContextMenu";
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
  const labelItems = (): MenuItem[] =>
    [...knownLabels().map((label) => ({ id: label, label, onSelect: () => act("set_label", { label }) })),
      { id: "none", label: "No label", separator: knownLabels().length > 0, onSelect: () => act("set_label", { label: "" }) }];
  return (
    <div class="toolbar" role="toolbar" aria-label="Torrent actions">
      <StatusSelect />
      <Button compact icon="play" disabled={off()} tip="Start" shortcut="Space" onClick={() => act("start")}>Start</Button>
      <Button compact icon="pause" disabled={off()} tip="Pause" shortcut="Space" onClick={() => act("pause")}>Pause</Button>
      <Button compact icon="stop" disabled={off()} tip="Stop" onClick={() => act("stop")}>Stop</Button>
      <span class="toolbar-divider" aria-hidden="true" />
      <Button compact disabled={off()} tip="Check the data on disk" onClick={() => act("recheck")}>Force recheck</Button>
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
      <Button compact disabled tip="Moving data isn't available yet">Move data</Button>
      <Button compact disabled={off()} tip="Raise priority" onClick={() => bumpPriority(1)}>Priority ↑</Button>
      <Button compact disabled={off()} tip="Lower priority" onClick={() => bumpPriority(-1)}>Priority ↓</Button>
      <Button compact variant="danger" disabled tip="Removing isn't available yet" shortcut="Del">Remove</Button>
      <span class="toolbar-readout num" aria-live="polite">
        {count(selected())} selected · {count((view.version(), view.length))} of {count((live.store.rowsVersion(), live.store.count))} shown
      </span>
      {labels() && <Menu label="Set label" x={labels()!.x} y={labels()!.y} items={labelItems()} onClose={() => setLabels(null)} />}
    </div>
  );
}
