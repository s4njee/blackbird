import { Menu, type MenuItem } from "../../components/Menu";
import { act, actionsAvailable, copyMagnet, filesAvailable, requestRecheck, requestRemove } from "../../lib/actions";
import { live, selection } from "../../lib/app";
import { openDialog } from "../../lib/dialogs";
import { labelMenuItems } from "../actions/labelItems";
import { downloadTorrent } from "../../lib/download";
import { tagMenuItems } from "../../lib/tags";
import { requestExtraction } from "../../lib/extract";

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

/** The row context menu (frame 1a), for the selection. */
export function TorrentMenu(props: { x: number; y: number; hash: string; onClose: () => void }) {
  const offline = !actionsAvailable();
  const queue = live.global()?.queueLease != null;
  const items: MenuItem[] = [
    { id: "start", label: "Start", shortcut: "Space", disabled: offline, onSelect: () => act("start") },
    { id: "pause", label: "Pause", disabled: offline, onSelect: () => act("pause") },
    { id: "stop", label: "Stop", disabled: offline, onSelect: () => act("stop") },
    ...(queue ? [{ id: "force", label: "Force start", disabled: offline, onSelect: () => act("force_start") }] : []),
    { id: "recheck", label: "Force recheck", separator: true, disabled: offline, onSelect: requestRecheck },
    { id: "reannounce", label: "Force reannounce", disabled: offline, onSelect: () => act("reannounce") },
    { id: "label", label: "Set label", disabled: offline, items: labelMenuItems("label-") },
    { id: "tags", label: "Tags", disabled: offline, items: tagMenuItems("tag-") },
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
    { id: "move", label: "Move data…", disabled: offline, onSelect: () => openDialog({ kind: "move" }) },
    { id: "extract", label: "Extract now", disabled: offline || !filesAvailable(), onSelect: () => void requestExtraction(props.hash) },
    { id: "limits", label: "Share limits…", disabled: offline, onSelect: () => openDialog({ kind: "limits" }) },
    {
      id: "download",
      label: filesAvailable() ? "Download" : "Download (files not reachable)",
      disabled: !filesAvailable(),
      onSelect: () => void downloadTorrent(selection.focused() ?? props.hash),
    },
    { id: "magnet", label: "Copy magnet link", onSelect: () => copyMagnet(selection.focused() ?? props.hash) },
    { id: "remove", label: "Remove", shortcut: "Del", separator: true, disabled: offline, onSelect: () => requestRemove(false) },
    {
      id: "remove-data",
      label: filesAvailable() ? "Remove + data" : "Remove + data (files not reachable)",
      shortcut: "⇧Del",
      danger: true,
      disabled: offline,
      onSelect: () => requestRemove(true),
    },
  ];
  return <Menu label="Torrent actions" x={props.x} y={props.y} items={items} onClose={props.onClose} />;
}
