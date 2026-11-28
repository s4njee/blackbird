import type { MenuItem } from "../../components/Menu";
import { act } from "../../lib/actions";
import { openDialog } from "../../lib/dialogs";
import { knownLabels } from "../torrents/ContextMenu";

/** Set label ▸: labels in use, No label, then New label… (E19.3). */
export function labelMenuItems(prefix = ""): MenuItem[] {
  const labels = knownLabels();
  return [
    ...labels.map((label) => ({ id: `${prefix}${label}`, label, onSelect: () => act("set_label", { label }) })),
    { id: `${prefix}none`, label: "No label", separator: labels.length > 0, onSelect: () => act("set_label", { label: "" }) },
    { id: `${prefix}new`, label: "New label…", onSelect: () => openDialog({ kind: "label" }) },
  ];
}
