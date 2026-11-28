import { Modal } from "../../components/Modal";

const shortcuts: [string, string][] = [
  ["/", "Filter torrents"],
  ["Space", "Start or pause the selection"],
  ["↑ ↓", "Move the cursor (⇧ extends the selection)"],
  ["PgUp PgDn Home End", "Move by a page or to the ends"],
  ["Ctrl+A", "Select every torrent shown"],
  ["Del", "Remove the selection"],
  ["⇧Del", "Remove the selection and delete its data"],
  ["Ctrl+O", "Add .torrent files"],
  ["Ctrl+U", "Add magnet links"],
  ["Esc", "Close a menu or dialog, then clear the selection"],
  ["Ctrl+J", "Show or hide the details"],
  ["Ctrl+B", "Show or hide the sidebar"],
  ["?", "This list"],
];

export function ShortcutHelp(props: { onClose: () => void }) {
  return (
    <Modal title="Keyboard shortcuts" onClose={props.onClose}>
      <dl class="shortcuts">
        {shortcuts.map(([keys, action]) => (
          <>
            <dt>
              <kbd>{keys}</kbd>
            </dt>
            <dd>{action}</dd>
          </>
        ))}
      </dl>
    </Modal>
  );
}
