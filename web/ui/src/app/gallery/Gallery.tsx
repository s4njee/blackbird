import { createSignal } from "solid-js";
import { Button } from "../../components/Button";
import { Checkbox, Chip, Input, SegmentedControl, Select } from "../../components/Field";
import { Menu, type MenuItem } from "../../components/Menu";
import { Modal } from "../../components/Modal";
import { ProgressBar } from "../../components/Progress";
import { Sparkline } from "../../components/Sparkline";
import { Splitter } from "../../components/Splitter";
import { Tabs } from "../../components/Tabs";
import { toast } from "../../components/Toast";
import "./gallery.css";

/** Every component in each state, for review and the axe check (E16.6). */
export function Gallery() {
  const [checked, setChecked] = createSignal(true);
  const [mode, setMode] = createSignal("magnet");
  const [tab, setTab] = createSignal("files");
  const [menu, setMenu] = createSignal<{ x: number; y: number } | null>(null);
  const [modal, setModal] = createSignal(false);
  const [size, setSize] = createSignal(120);
  const items: MenuItem[] = [
    { id: "start", label: "Start" },
    { id: "pause", label: "Pause" },
    { id: "label", label: "Set label", separator: true, items: [{ id: "iso", label: "iso" }, { id: "new", label: "New label…" }] },
    { id: "remove", label: "Remove", shortcut: "Del", separator: true },
    { id: "data", label: "Remove + data", shortcut: "⇧Del", danger: true },
  ];
  return (
    <main class="gallery">
      <h1>Components</h1>
      <section>
        <h2>Buttons</h2>
        <div class="gallery-row">
          <Button variant="primary" icon="plus">Add torrent</Button>
          <Button compact icon="play" tip="Start" shortcut="Space">Start</Button>
          <Button compact disabled icon="pause">Pause</Button>
          <Button variant="danger" compact>Remove</Button>
          <Button variant="icon" icon="settings" label="Settings" tip="Settings" />
          <Button variant="icon" icon="gauge" label="Alternative limits" pressed />
          <Button variant="ghost">Clear filters</Button>
        </div>
      </section>
      <section>
        <h2>Fields</h2>
        <div class="gallery-row">
          <Input label="Filter torrents" hideLabel icon="search" placeholder="Filter torrents…" />
          <Input label="Destination" value="/mnt/data/downloads" />
          <Input label="Port" value="70000" invalid="Expected a port from 1 to 65535" />
          <Select label="Label" value="iso" options={[{ value: "iso", label: "iso" }, { value: "archive", label: "archive" }]} />
          <Checkbox label="Start immediately" checked={checked()} onChange={setChecked} />
          <Checkbox label="Some selected" checked={false} indeterminate />
          <SegmentedControl label="Source" value={mode()} onChange={setMode} options={[{ value: "magnet", label: "Magnet / URL" }, { value: "file", label: ".torrent file" }]} />
        </div>
      </section>
      <section>
        <h2>Chips and progress</h2>
        <div class="gallery-row">
          <Chip tone="accent">iso</Chip>
          <Chip tone="up">kernel</Chip>
          <Chip tone="warn">archive</Chip>
          <Chip tone="apps">apps</Chip>
          <Chip tone="error">media</Chip>
          <Chip>other</Chip>
          <Chip tone="dim">Skip</Chip>
        </div>
        <div class="gallery-bars">
          <ProgressBar fraction={0.614} />
          <ProgressBar fraction={1} />
          <ProgressBar fraction={0.126} stopped />
        </div>
      </section>
      <section>
        <h2>Tabs, sparkline, splitter</h2>
        <Tabs label="Details" idPrefix="gallery" active={tab()} onChange={setTab} tabs={[{ id: "files", label: "Files" }, { id: "peers", label: "Peers" }, { id: "trackers", label: "Trackers" }]} end={<span>debian-13.1.0-amd64-DVD-1.iso</span>} />
        <div id="gallery-panel" role="tabpanel" aria-labelledby={`gallery-tab-${tab()}`} class="gallery-panel">
          {tab()} panel
        </div>
        <Sparkline label="Download and upload, last 5 minutes" down={[1, 4, 3, 8, 6, 9, 7]} up={[1, 2, 1, 3, 2, 2, 4]} />
        <div class="gallery-split">
          <div class="gallery-pane gallery-pane-sized" style={{ height: `${size()}px` }}>Pane, {size()} px</div>
          <Splitter label="Resize the pane" orientation="horizontal" value={size()} min={60} max={240} direction={1} onResize={setSize} />
        </div>
      </section>
      <section>
        <h2>Menu, modal, toasts</h2>
        <div class="gallery-row">
          <Button onClick={(e) => setMenu({ x: (e.currentTarget as HTMLElement).getBoundingClientRect().left, y: (e.currentTarget as HTMLElement).getBoundingClientRect().bottom })}>Open menu</Button>
          <Button onClick={() => setModal(true)}>Open dialog</Button>
          <Button onClick={() => toast("info", "Started 3 torrents")}>Info toast</Button>
          <Button onClick={() => toast("error", "rtorrent refused: Could not find info-hash.")}>Error toast</Button>
        </div>
        {menu() && <Menu label="Torrent actions" x={menu()!.x} y={menu()!.y} items={items} onClose={() => setMenu(null)} />}
        {modal() && (
          <Modal title="Remove 3 torrents?" onClose={() => setModal(false)} footer={<><Button onClick={() => setModal(false)}>Cancel</Button><Button variant="primary" onClick={() => setModal(false)}>Remove</Button></>}>
            <p>The data stays on disk.</p>
            <Checkbox label="Don't ask again" checked={false} />
          </Modal>
        )}
      </section>
    </main>
  );
}
