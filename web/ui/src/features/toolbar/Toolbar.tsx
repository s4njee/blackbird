import { createMemo, createSignal } from "solid-js";
import { Button } from "../../components/Button";
import { Menu, type MenuItem } from "../../components/Menu";
import { labelMenuItems } from "../actions/labelItems";
import { tagMenuItems } from "../../lib/tags";
import { Icon } from "../../components/Icon";
import { act, actionsAvailable, bumpPriority, copyMagnet, requestRecheck, requestRemove } from "../../lib/actions";
import { openDialog } from "../../lib/dialogs";
import { live, selection, view } from "../../lib/app";
import { count } from "../../lib/table/format";
import { StatusSelect } from "../sidebar/Sidebar";
import "./toolbar.css";

type MenuKind = "label" | "tags" | "priority" | "more";

/** The action toolbar (frame 1a). Buttons apply to the whole selection. */
export function Toolbar() {
  const [menu, setMenu] = createSignal<{ kind: MenuKind; x: number; y: number } | null>(null, { ownedWrite: true });
  const open = (kind: MenuKind, event: MouseEvent, alignRight = false) => {
    const r = (event.currentTarget as HTMLElement).getBoundingClientRect();
    setMenu({ kind, x: alignRight ? r.right - 196 : r.left, y: r.bottom + 2 });
  };
  const selected = createMemo(() => {
    selection.version();
    view.version();
    live.store.rowsVersion();
    return selection.count();
  });
  const off = () => selected() === 0 || !actionsAvailable();
  const priorityItems = (): MenuItem[] => [
    { id: "raise", label: "Raise", onSelect: () => bumpPriority(1) },
    { id: "lower", label: "Lower", onSelect: () => bumpPriority(-1) },
    ...(["High", "Normal", "Low", "Off"] as const).map((label, i) => ({
      id: label.toLowerCase(),
      label,
      separator: i === 0,
      onSelect: () => act("set_priority", { priority: 3 - i }),
    })),
  ];
  // Less frequent actions, all of which the row menu has too.
  const moreItems = (): MenuItem[] => [
    { id: "reannounce", label: "Force reannounce", onSelect: () => act("reannounce") },
    {
      id: "queue",
      label: "Queue",
      items: (["top", "up", "down", "bottom"] as const).map((move) => ({
        id: `queue-${move}`,
        label: { top: "Move to top", up: "Move up", down: "Move down", bottom: "Move to bottom" }[move],
        onSelect: () => act("queue_move", { queueMove: move }),
      })),
    },
    { id: "magnet", label: "Copy magnet link", disabled: !selection.focused(), onSelect: () => copyMagnet(selection.focused()!) },
    { id: "remove-data", label: "Remove + data", shortcut: "⇧Del", separator: true, danger: true, onSelect: () => requestRemove(true) },
  ];
  const menuItems = (): MenuItem[] => {
    switch (menu()?.kind) {
      case "label":
        return labelMenuItems();
      case "tags":
        return tagMenuItems();
      case "priority":
        return priorityItems();
      default:
        return moreItems();
    }
  };
  const menuNames: Record<MenuKind, string> = { label: "Set label", tags: "Tags", priority: "Priority", more: "More actions" };
  return (
    <div class="toolbar" role="toolbar" aria-label="Torrent actions">
      <StatusSelect />
      <Button compact icon="play-fill" disabled={off()} tip="Start" shortcut="Space" onClick={() => act("start")}>Start</Button>
      <Button compact icon="pause-fill" disabled={off()} tip="Pause" shortcut="Space" onClick={() => act("pause")}>Pause</Button>
      <Button compact icon="stop-fill" disabled={off()} tip="Stop" onClick={() => act("stop")}>Stop</Button>
      <span class="toolbar-divider" aria-hidden="true" />
      <Button compact disabled={off()} tip="Check the data on disk" onClick={requestRecheck}>Force recheck</Button>
      <Button
        compact
        disabled={off()}
        tip="Set label"
        onClick={(e) => open("label", e)}
      >
        Set label
      </Button>
      <Button compact disabled={off()} tip="Add or remove tags" onClick={(e) => open("tags", e)}>
        Tags
      </Button>
      <Button compact disabled={off()} tip="Move to another folder" onClick={() => openDialog({ kind: "move" })}>Move data</Button>
      <Button compact class="toolbar-select" disabled={off()} tip="Set the priority" onClick={(e) => open("priority", e)}>
        <span class="toolbar-select-label">Priority</span>
        <span class="toolbar-select-value">Set…</span>
        <Icon name="chevron-down" size={11} class="toolbar-select-caret" />
      </Button>
      <Button compact variant="danger" disabled={off()} tip="Remove from rtorrent" shortcut="Del" onClick={() => requestRemove(false)}>Remove</Button>
      <span class="toolbar-spacer" />
      <Button compact variant="icon" class="toolbar-more" icon="more" label="More actions" tip="More actions" disabled={off()} onClick={(e) => open("more", e, true)} />
      <span class="toolbar-readout num" aria-live="polite">
        {count(selected())} selected · {count((view.version(), view.length))} of {count((live.store.rowsVersion(), live.store.count))} shown
      </span>
      {menu() && (
        <Menu
          label={menuNames[menu()!.kind]}
          x={menu()!.x}
          y={menu()!.y}
          items={menuItems()}
          onClose={() => setMenu(null)}
        />
      )}
    </div>
  );
}
