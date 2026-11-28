import { Menu, type MenuItem } from "../../components/Menu";
import { act, actionsAvailable, copyMagnet } from "../../lib/actions";
import { live, selection } from "../../lib/app";

/** Labels in use, for the Set label submenu. */
export function knownLabels(): string[] {
  const labels = new Set<string>();
  const store = live.store;
  for (const slot of store.slots()) {
    const label = store.labelOf(slot);
    if (label) labels.add(label);
  }
  return [...labels].sort((a, b) => a.localeCompare(b));
}

/** Not built yet: dialogs for these arrive with the add/remove/move work (E19). */
const later = "Not available yet";

/** The row context menu (frame 1a), for the selection. */
export function TorrentMenu(props: { x: number; y: number; hash: string; onClose: () => void }) {
  const offline = !actionsAvailable();
  const queue = live.global()?.queueLease != null;
  const items: MenuItem[] = [
    { id: "start", label: "Start", shortcut: "Space", disabled: offline, onSelect: () => act("start") },
    { id: "pause", label: "Pause", disabled: offline, onSelect: () => act("pause") },
    { id: "stop", label: "Stop", disabled: offline, onSelect: () => act("stop") },
    ...(queue ? [{ id: "force", label: "Force start", disabled: offline, onSelect: () => act("force_start") }] : []),
    { id: "recheck", label: "Force recheck", separator: true, disabled: offline, onSelect: () => act("recheck") },
    {
      id: "label",
      label: "Set label",
      disabled: offline,
      items: [
        ...knownLabels().map((label) => ({ id: `label-${label}`, label, onSelect: () => act("set_label", { label }) })),
        { id: "label-none", label: "No label", separator: knownLabels().length > 0, onSelect: () => act("set_label", { label: "" }) },
        { id: "label-new", label: "New label…", disabled: true },
      ],
    },
    {
      id: "queue",
      label: "Queue",
      disabled: offline,
      items: (["top", "up", "down", "bottom"] as const).map((move) => ({
        id: `queue-${move}`,
        label: { top: "Move to top", up: "Move up", down: "Move down", bottom: "Move to bottom" }[move],
        onSelect: () => act("queue_move", { queueMove: move }),
      })),
    },
    { id: "move", label: `Move data… (${later.toLowerCase()})`, disabled: true },
    { id: "magnet", label: "Copy magnet link", onSelect: () => copyMagnet(selection.focused() ?? props.hash) },
    { id: "remove", label: "Remove", shortcut: "Del", separator: true, danger: true, disabled: true },
    { id: "remove-data", label: "Remove + data", shortcut: "⇧Del", danger: true, disabled: true },
  ];
  return <Menu label="Torrent actions" x={props.x} y={props.y} items={items} onClose={props.onClose} />;
}
