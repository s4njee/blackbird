import { createEffect, createSignal } from "solid-js";
import { Icon } from "../../components/Icon";
import { api } from "../../lib/api";
import { live } from "../../lib/app";
import type { Transfer } from "../../lib/live/protocol";
import * as format from "../../lib/table/format";
import { copyText, slotOf } from "./common";

/** The facts column (frame 1a): live numbers from the row, and the piece layout fetched once per torrent. */
export function Facts(props: { hash: string }) {
  const [extra, setExtra] = createSignal<Transfer | null>(null, { ownedWrite: true });
  createEffect(
    () => props.hash,
    (hash) => {
      setExtra(null);
      api<Transfer>(`torrents/${hash}/transfer`)
        .then((t) => props.hash === hash && setExtra(t))
        .catch(() => undefined);
    },
  );
  const slot = () => slotOf(props.hash);
  const s = live.store;
  const value = <T,>(read: (slot: number) => T, fallback: T): T => {
    const at = slot();
    return at === undefined ? fallback : read(at);
  };
  const rows: { key: string; value: () => string; tone?: string; copy?: string }[] = [
    { key: "Hash", value: () => props.hash.toLowerCase(), copy: "Info hash" },
    { key: "Downloaded", value: () => value((i) => format.bytes(s.completed[i]), "—") },
    { key: "Uploaded", value: () => value((i) => format.bytes(s.uploaded[i]), "—") },
    { key: "Ratio", value: () => value((i) => format.ratio(s.ratio[i]), "—") },
    { key: "Pieces", value: () => (extra() ? `${format.count(extra()!.pieces)} × ${format.bytes(extra()!.pieceSize)}` : "—") },
    { key: "Peers", value: () => value((i) => `${format.count(s.seeds[i])} seeds · ${format.count(s.peers[i])} peers`, "—") },
    { key: "Down rate", value: () => value((i) => format.rate(s.down[i]), "—"), tone: "fact-down" },
    { key: "Up rate", value: () => value((i) => format.rate(s.up[i]), "—"), tone: "fact-up" },
    { key: "Path", value: () => value((i) => s.directoryOf(i), "—"), copy: "Path" },
    { key: "Added", value: () => value((i) => format.added(s.added[i]), "—") },
    { key: "Private", value: () => (extra() ? (extra()!.private ? "Yes" : "No") : "—") },
  ];
  return (
    <dl class="facts num">
      {rows.map((row) => (
        <div class="fact">
          <dt>{row.key}</dt>
          <dd class={row.tone} title={row.value()}>
            <span class="fact-value">{row.value()}</span>
            {row.copy && (
              <button type="button" class="fact-copy" aria-label={`Copy ${row.copy.toLowerCase()}`} title={`Copy ${row.copy.toLowerCase()}`} onClick={() => copyText(row.value(), row.copy!)}>
                <Icon name="copy" size={11} />
              </button>
            )}
          </dd>
        </div>
      ))}
    </dl>
  );
}
