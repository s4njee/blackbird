import { createSignal, createUniqueId, For } from "solid-js";
import { aria } from "../../../components/aria";
import { Button } from "../../../components/Button";
import { Menu, type MenuItem } from "../../../components/Menu";
import { Modal } from "../../../components/Modal";
import { toast } from "../../../components/Toast";
import { api, ApiError } from "../../../lib/api";
import { act, actionsAvailable } from "../../../lib/actions";
import type { Tracker } from "../../../lib/live/protocol";
import { count } from "../../../lib/table/format";
import { copyText, untilText } from "../common";

export type TrackerState = "working" | "failing" | "waiting" | "disabled" | "pseudo";

const pseudo = (t: Tracker) => t.url.startsWith("[");

/** A tracker row's state and status text (frame 1b colours). */
export function trackerStatus(t: Tracker): { state: TrackerState; text: string } {
  if (pseudo(t)) return { state: "pseudo", text: t.enabled ? "Enabled" : "Disabled" };
  if (!t.enabled) return { state: "disabled", text: "Disabled" };
  if (t.failures > 0) return { state: "failing", text: t.failures === 1 ? "Timed out" : `Failed ×${t.failures}` };
  if (t.seeds !== null) return { state: "working", text: "Working" };
  return { state: "waiting", text: "Not contacted yet" };
}

/** Whether an announce URL is one rtorrent will take. */
export function announceProblem(url: string): string | undefined {
  try {
    const u = new URL(url);
    if (!["http:", "https:", "udp:"].includes(u.protocol) || !u.host) return "needs an http, https or udp URL";
    return undefined;
  } catch {
    return "not a URL";
  }
}

function AddTrackers(props: { hash: string; groups: number; onClose: () => void }) {
  const id = createUniqueId();
  const [text, setText] = createSignal("", { ownedWrite: true });
  const [busy, setBusy] = createSignal(false, { ownedWrite: true });
  const lines = () => text().split("\n").map((l) => l.trim()).filter(Boolean);
  const bad = () => lines().flatMap((l, i) => (announceProblem(l) ? [`Line ${i + 1}: ${announceProblem(l)}`] : []));
  const submit = async () => {
    if (!lines().length || bad().length || busy()) return;
    setBusy(true);
    try {
      // Each new tracker gets its own tier after the existing ones.
      for (const [i, url] of lines().entries()) {
        await api(`torrents/${props.hash}/trackers`, { method: "POST", body: { action: "add", url, group: props.groups + i } });
      }
      toast("info", lines().length === 1 ? "Tracker added" : `${count(lines().length)} trackers added`);
      props.onClose();
    } catch (error) {
      toast("error", error instanceof ApiError ? error.message : "The server can't be reached.");
    } finally {
      setBusy(false);
    }
  };
  return (
    <Modal
      title="Add trackers"
      onClose={props.onClose}
      footer={
        <>
          <Button onClick={props.onClose}>Cancel</Button>
          <Button variant="primary" disabled={!lines().length || bad().length > 0 || busy()} onClick={submit}>
            Add
          </Button>
        </>
      }
    >
      <div class="field">
        <label class="field-label" for={id}>
          Announce URLs — one per line
        </label>
        <textarea id={id} class="add-links" value={text()} autofocus spellcheck={false} placeholder="udp://tracker.example.org:1337/announce" onInput={(e) => setText(e.currentTarget.value)} />
        {bad().length > 0 && (
          <ul class="add-bad">
            <For each={bad()}>{(line) => <li>{line}</li>}</For>
          </ul>
        )}
      </div>
    </Modal>
  );
}

/** Trackers tab (frame 1b, E20.4). Indexes are t.multicall's; DHT and PEX rows come last. */
export function TrackersTab(props: { hash: string; trackers: readonly Tracker[] }) {
  const [chosen, setChosen] = createSignal<number | null>(null, { ownedWrite: true });
  const [menu, setMenu] = createSignal<{ x: number; y: number; index: number } | null>(null, { ownedWrite: true });
  const [adding, setAdding] = createSignal(false, { ownedWrite: true });
  const real = () => props.trackers.filter((t) => !pseudo(t)).length;
  const selected = () => (chosen() !== null ? props.trackers[chosen()!] : undefined);

  const setEnabled = async (index: number, enabled: boolean) => {
    try {
      await api(`torrents/${props.hash}/trackers`, { method: "POST", body: { action: enabled ? "enable" : "disable", index } });
      toast("info", enabled ? "Tracker enabled" : "Tracker disabled");
    } catch (error) {
      toast("error", error instanceof ApiError ? error.message : "The server can't be reached.");
    }
  };
  const items = (index: number): MenuItem[] => {
    const t = props.trackers[index];
    const off = !actionsAvailable() || pseudo(t);
    return [
      { id: "copy", label: "Copy URL", disabled: pseudo(t), onSelect: () => copyText(t.url, "Tracker URL") },
      t.enabled
        ? { id: "disable", label: "Disable", separator: true, disabled: off, onSelect: () => setEnabled(index, false) }
        : { id: "enable", label: "Enable", separator: true, disabled: off, onSelect: () => setEnabled(index, true) },
    ];
  };

  return (
    <div class="trackers">
      <ul class="tracker-list" role="listbox" aria-label="Trackers" tabindex={0}>
        <For each={props.trackers} keyed={false}>
          {(tracker, index) => {
            const status = () => trackerStatus(tracker());
            return (
              <li
                class={["tracker-row", `tracker-${status().state}`, { "row-selected": chosen() === index }]}
                role="option"
                aria-selected={aria(chosen() === index)}
                onClick={() => setChosen(index)}
                onContextMenu={(e) => {
                  e.preventDefault();
                  setChosen(index);
                  setMenu({ x: e.clientX, y: e.clientY, index });
                }}
              >
                <span class="tracker-dot" aria-hidden="true" />
                <span class="tracker-url" title={tracker().url}>{tracker().url}</span>
                <span class="tracker-status" title={tracker().failures ? `${count(tracker().failures)} failed announces` : undefined}>{status().text}</span>
                <span class="tracker-swarm num" title="Seeds / leechers from the last scrape">
                  {tracker().url === "[DHT]" ? `${count(tracker().peers ?? 0)} nodes` : tracker().seeds === null ? "— / —" : `${count(tracker().seeds!)} / ${count(tracker().peers ?? 0)}`}
                </span>
                <span class="tracker-next num">{pseudo(tracker()) ? "" : untilText(tracker().nextAnnounce)}</span>
              </li>
            );
          }}
        </For>
      </ul>
      <div class="tracker-footer">
        <Button compact icon="plus" disabled={!actionsAvailable()} onClick={() => setAdding(true)}>Add tracker</Button>
        <Button compact icon="refresh" disabled={!actionsAvailable()} onClick={() => act("reannounce", {}, { hashes: [props.hash] })}>Force reannounce</Button>
        <Button
          compact
          variant="danger"
          tip="rtorrent can't delete or edit trackers, so Remove disables the selected one"
          disabled={!actionsAvailable() || !selected() || pseudo(selected()!) || !selected()!.enabled}
          onClick={() => chosen() !== null && setEnabled(chosen()!, false)}
        >
          Remove
        </Button>
      </div>
      {menu() && <Menu label="Tracker actions" x={menu()!.x} y={menu()!.y} items={items(menu()!.index)} onClose={() => setMenu(null)} />}
      {adding() && <AddTrackers hash={props.hash} groups={real()} onClose={() => setAdding(false)} />}
    </div>
  );
}
