import { createMemo, createSignal, For } from "solid-js";
import { aria } from "../../../components/aria";
import { Icon } from "../../../components/Icon";
import { Menu, type MenuItem } from "../../../components/Menu";
import { toast } from "../../../components/Toast";
import { Tooltip } from "../../../components/Tooltip";
import { api, ApiError } from "../../../lib/api";
import { actionsAvailable } from "../../../lib/actions";
import type { Peer } from "../../../lib/live/protocol";
import { count, rate } from "../../../lib/table/format";
import { copyText, createWindow } from "../common";

const rowHeight = 27;
type Key = "address" | "port" | "client" | "have" | "down" | "up" | "flags";
const columns: { id: Key; label: string; right?: boolean }[] = [
  { id: "address", label: "IP" },
  { id: "port", label: "Port", right: true },
  { id: "client", label: "Client" },
  { id: "have", label: "Have" },
  { id: "down", label: "Down", right: true },
  { id: "up", label: "Up", right: true },
  { id: "flags", label: "Flags", right: true },
];

export const flagLegend = "E encrypted · O obfuscated · I incoming · S snubbed · P preferred · U unwanted";

/** An address with its port, bracketing IPv6. */
export function endpoint(peer: Pick<Peer, "address" | "port">): string {
  return peer.address.includes(":") ? `[${peer.address}]:${peer.port}` : `${peer.address}:${peer.port}`;
}

/** Sorts peers by a column; addresses sort numerically for IPv4. */
export function sortPeers(peers: readonly Peer[], key: Key, descending: boolean): Peer[] {
  const ip = (a: string) => (/^\d+\.\d+\.\d+\.\d+$/.test(a) ? a.split(".").map((n) => n.padStart(3, "0")).join(".") : a.toLowerCase());
  const value = (p: Peer) => (key === "address" ? ip(p.address) : key === "client" || key === "flags" ? p[key].toLowerCase() : p[key]);
  const sign = descending ? -1 : 1;
  return [...peers].sort((a, b) => {
    const x = value(a);
    const y = value(b);
    return x < y ? -sign : x > y ? sign : endpoint(a) < endpoint(b) ? -1 : 1;
  });
}

/** Peers tab (frame 1b, E20.3). */
export function PeersTab(props: { hash: string; peers: readonly Peer[] }) {
  const [sort, setSort] = createSignal<{ key: Key; descending: boolean }>({ key: "down", descending: true }, { ownedWrite: true });
  const [chosen, setChosen] = createSignal<string | null>(null, { ownedWrite: true });
  const [menu, setMenu] = createSignal<{ x: number; y: number; peer: Peer } | null>(null, { ownedWrite: true });
  const sorted = createMemo(() => sortPeers(props.peers, sort().key, sort().descending));
  const win = createWindow(rowHeight, () => sorted().length);
  const visible = createMemo(() => {
    const { first, last } = win.range();
    return sorted().slice(first, last).map((peer, i) => ({ peer, index: first + i }));
  });
  const sortBy = (key: Key) => setSort((s) => ({ key, descending: s.key === key ? !s.descending : key === "down" || key === "up" || key === "have" }));

  const act = async (action: "disconnect" | "ban", peer: Peer) => {
    try {
      await api(`torrents/${props.hash}/peers`, { method: "POST", body: { action, ids: [peer.id] } });
      toast("info", `${action === "ban" ? "Banned" : "Disconnected"} ${endpoint(peer)}`);
    } catch (error) {
      toast("error", error instanceof ApiError ? error.message : "The server can't be reached.");
    }
  };
  const items = (peer: Peer): MenuItem[] => [
    { id: "copy", label: "Copy address", onSelect: () => copyText(endpoint(peer), "Address") },
    { id: "disconnect", label: "Disconnect", separator: true, disabled: !actionsAvailable() || !peer.id, onSelect: () => act("disconnect", peer) },
    { id: "ban", label: "Ban", danger: true, disabled: !actionsAvailable() || !peer.id, onSelect: () => act("ban", peer) },
  ];

  return (
    <div class="peers">
      <h3 class="detail-caption">Peers — {count(props.peers.length)} connected</h3>
      <div class="detail-table" role="grid" aria-label="Peers" aria-rowcount={sorted().length + 1} tabindex={0} ref={win.ref} onScroll={win.onScroll}>
        <div class="detail-head peers-grid" role="row" aria-rowindex={1}>
          {columns.map((c) => (
            <span role="columnheader" class={{ "cell-right": !!c.right }} aria-sort={sort().key === c.id ? (sort().descending ? "descending" : "ascending") : "none"}>
              <button type="button" class="detail-sort" onClick={() => sortBy(c.id)}>
                {c.label}
                {sort().key === c.id && <Icon name={sort().descending ? "chevron-down" : "chevron-up"} size={9} />}
              </button>
              {c.id === "flags" && (
                <Tooltip text={flagLegend}>
                  <span class="flag-help" tabindex={0} aria-label={`Flags: ${flagLegend}`}>?</span>
                </Tooltip>
              )}
            </span>
          ))}
        </div>
        <div class="detail-track" role="none" style={{ height: `${sorted().length * rowHeight}px` }}>
          <For each={visible()} keyed={false}>
            {(item) => {
              const peer = () => item().peer;
              const key = () => endpoint(peer());
              return (
                <div
                  class={["detail-row", "peers-grid", { "row-selected": chosen() === key() }]}
                  role="row"
                  aria-rowindex={item().index + 2}
                  aria-selected={aria(chosen() === key())}
                  style={{ transform: `translateY(${item().index * rowHeight}px)` }}
                  onClick={() => setChosen(key())}
                  onContextMenu={(e) => {
                    e.preventDefault();
                    setChosen(key());
                    setMenu({ x: e.clientX, y: e.clientY, peer: peer() });
                  }}
                >
                  <span role="gridcell" title={peer().address}>{peer().address}</span>
                  <span role="gridcell" class="cell-right">{peer().port}</span>
                  <span role="gridcell" title={peer().client}>{peer().client || "—"}</span>
                  <span role="gridcell">
                    <span class="have-track" role="img" aria-label={`Has ${Math.round(peer().have * 100)}%`}>
                      <span class="have-fill" style={{ "--fill": String(peer().have) }} />
                    </span>
                  </span>
                  <span role="gridcell" class={["cell-right", peer().down > 0 ? "rate-down" : "cell-idle"]}>{rate(peer().down)}</span>
                  <span role="gridcell" class={["cell-right", peer().up > 0 ? "rate-up" : "cell-idle"]}>{rate(peer().up)}</span>
                  <span role="gridcell" class="cell-right peer-flags">{peer().flags || "—"}</span>
                </div>
              );
            }}
          </For>
        </div>
        {props.peers.length === 0 && <p class="detail-empty detail-overlay">No peers connected</p>}
      </div>
      {menu() && <Menu label="Peer actions" x={menu()!.x} y={menu()!.y} items={items(menu()!.peer)} onClose={() => setMenu(null)} />}
    </div>
  );
}
