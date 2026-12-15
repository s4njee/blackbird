import { createEffect, createMemo, createSignal, For, Show } from "solid-js";
import { aria } from "../../../components/aria";
import { Menu, type MenuItem } from "../../../components/Menu";
import { ProgressBar, progressLabel } from "../../../components/Progress";
import { toast } from "../../../components/Toast";
import { api, ApiError } from "../../../lib/api";
import { actionsAvailable, filesAvailable, noFilesReason } from "../../../lib/actions";
import { downloadFile, downloadFolder } from "../../../lib/download";
import { isArchive, requestExtraction } from "../../../lib/extract";
import { Icon } from "../../../components/Icon";
import type { File } from "../../../lib/live/protocol";
import { bytes } from "../../../lib/table/format";
import { createWindow } from "../common";
import { isMediaName, MediaInfoDialog, type MediaFile } from "./MediaInfo";
import { buildTree, flatten, type FileNode, type Priority } from "./tree";

const rowHeight = 26;
type Level = File["priority"];
const levels: { id: Level; label: string; key: string }[] = [
  { id: "high", label: "High", key: "H" },
  { id: "normal", label: "Normal", key: "N" },
  { id: "skip", label: "Skip", key: "S" },
];
const chipText: Record<Priority, string> = { high: "High", normal: "Normal", skip: "Skip", mixed: "Mixed" };

/** Files tab (E20.2): the torrent's files as a tree, with priorities. */
export function FilesTab(props: { hash: string; files: readonly File[] }) {
  const [collapsed, setCollapsed] = createSignal<Set<string>>(new Set(), { ownedWrite: true });
  const [selected, setSelected] = createSignal<Set<string>>(new Set(), { ownedWrite: true });
  const [cursor, setCursor] = createSignal<string | null>(null, { ownedWrite: true });
  const [menu, setMenu] = createSignal<{ x: number; y: number } | null>(null, { ownedWrite: true });
  const [mediaFile, setMediaFile] = createSignal<MediaFile | null>(null, { ownedWrite: true });
  createEffect(() => props.hash, () => { setMediaFile(null); });
  // Priorities set here show until a poll confirms them, or for 5 s.
  const [pending, setPending] = createSignal<Map<number, { priority: Level; at: number }>>(new Map(), { ownedWrite: true });
  createEffect(
    () => props.files,
    (list) => {
      if (!pending().size) return;
      const now = Date.now();
      const next = new Map([...pending()].filter(([i, p]) => list[i]?.priority !== p.priority && now - p.at < 5000));
      if (next.size !== pending().size) setPending(next);
    },
  );
  const files = createMemo(() => {
    const overrides = pending();
    const list = props.files;
    return overrides.size ? list.map((f, i) => (overrides.has(i) ? { ...f, priority: overrides.get(i)!.priority } : f)) : list;
  });
  const tree = createMemo(() => buildTree(files()));
  const rows = createMemo(() => flatten(tree(), collapsed()));
  const win = createWindow(rowHeight, () => rows().length);
  const visible = createMemo(() => {
    const { first, last } = win.range();
    return rows().slice(first, last).map((node, i) => ({ node, index: first + i }));
  });

  const targets = (): FileNode[] => {
    const keys = selected();
    const chosen = rows().filter((n) => keys.has(n.key));
    return chosen.length ? chosen : rows().filter((n) => n.key === cursor());
  };

  const setPriority = async (priority: Level, nodes = targets()) => {
    const indexes = [...new Set(nodes.flatMap((n) => n.files))].sort((a, b) => a - b);
    if (!indexes.length || !actionsAvailable()) return;
    setPending((current) => {
      const next = new Map(current);
      for (const i of indexes) next.set(i, { priority, at: Date.now() });
      return next;
    });
    try {
      await api(`torrents/${props.hash}/files/priority`, { method: "POST", body: { indexes, priority } });
    } catch (error) {
      setPending(new Map());
      toast("error", error instanceof ApiError ? error.message : "The server can't be reached.");
    }
  };

  const toggle = (node: FileNode, open?: boolean) => {
    if (!node.children.length) return;
    setCollapsed((current) => {
      const next = new Set(current);
      const isOpen = !next.has(node.key);
      if ((open ?? !isOpen) === isOpen) return current;
      if (isOpen) next.add(node.key);
      else next.delete(node.key);
      return next;
    });
  };

  const click = (node: FileNode, event: MouseEvent) => {
    const keys = new Set(event.ctrlKey || event.metaKey ? selected() : []);
    if (event.shiftKey && cursor()) {
      const list = rows();
      const a = list.findIndex((n) => n.key === cursor());
      const b = list.findIndex((n) => n.key === node.key);
      for (let i = Math.min(a, b); i <= Math.max(a, b); i++) if (i >= 0) keys.add(list[i].key);
    } else if (keys.has(node.key)) keys.delete(node.key);
    else keys.add(node.key);
    setSelected(keys);
    if (!event.shiftKey) setCursor(node.key);
  };

  const mediaProblem = (node: FileNode | undefined) => !node || node.children.length || node.files.length !== 1
    ? "Select one file."
    : !filesAvailable() ? noFilesReason : node.done < node.size ? "Wait for the file to finish downloading." : "";
  const inspect = (node: FileNode | undefined) => {
    if (node && !mediaProblem(node)) setMediaFile({ hash: props.hash, index: node.files[0], name: node.name });
  };
  const inspectTarget = () => {
    const chosen = targets();
    return chosen.length === 1 ? chosen[0] : undefined;
  };

  const keydown = (event: KeyboardEvent) => {
    const list = rows();
    if (!list.length) return;
    const at = Math.max(0, list.findIndex((n) => n.key === cursor()));
    const node = list[at];
    const move = (to: number) => {
      const next = list[Math.max(0, Math.min(list.length - 1, to))];
      setCursor(next.key);
      setSelected(new Set([next.key]));
      win.reveal(list.indexOf(next));
    };
    const key = event.key.toLowerCase();
    if (event.key === "ArrowDown") move(cursor() ? at + 1 : 0);
    else if (event.key === "ArrowUp") move(at - 1);
    else if (event.key === "Home") move(0);
    else if (event.key === "End") move(list.length - 1);
    else if (event.key === "ArrowRight") toggle(node, true);
    else if (event.key === "ArrowLeft") toggle(node, false);
    else if (event.key === "Enter") toggle(node);
    else if (!event.ctrlKey && !event.metaKey && !event.altKey && key === "i") inspect(inspectTarget() ?? (selected().size === 0 ? node : undefined));
    else if (!event.ctrlKey && !event.metaKey && levels.some((l) => l.key.toLowerCase() === key)) void setPriority(levels.find((l) => l.key.toLowerCase() === key)!.id);
    else return;
    event.preventDefault();
    event.stopPropagation();
  };

  const menuItems = (): MenuItem[] => [
    ...levels.map((l) => ({ id: l.id, label: `Priority: ${l.label}`, shortcut: l.key, disabled: !actionsAvailable(), onSelect: () => setPriority(l.id) })),
    { id: "media-info", label: "MediaInfo", shortcut: "I", disabled: !!mediaProblem(inspectTarget()), onSelect: () => inspect(inspectTarget()) },
    {
      id: "extract", label: "Extract now",
      disabled: !actionsAvailable() || !filesAvailable() || !targets().some((node) => node.files.some((i) => isArchive(files()[i]?.path ?? ""))),
      onSelect: () => void requestExtraction(props.hash, [...new Set(targets().flatMap((node) => node.files))]),
    },
  ];

  return (
    <div class="detail-table files-table" role="treegrid" aria-label="Files" aria-rowcount={rows().length + 1} aria-multiselectable="true" tabindex={0} ref={win.ref} onScroll={win.onScroll} onKeyDown={keydown}>
      <div class="detail-head files-grid" role="row" aria-rowindex={1}>
        <span role="columnheader">File</span>
        <span role="columnheader" class="cell-right">Size</span>
        <span role="columnheader">Progress</span>
        <span role="columnheader" class="cell-right">Done</span>
        <span role="columnheader">Priority</span>
        <span role="columnheader" class="visually-hidden">File actions</span>
      </div>
      <div class="detail-track" role="none" style={{ height: `${rows().length * rowHeight}px` }}>
        <For each={visible()} keyed={false}>
          {(item) => {
            const node = () => item().node;
            const fraction = () => (node().size > 0 ? node().done / node().size : 1);
            const folder = () => node().children.length > 0;
            const open = () => folder() && !collapsed().has(node().key);
            return (
              <div
                class={["detail-row", "files-grid", { "row-selected": selected().has(node().key), "row-cursor": cursor() === node().key, "file-skip": node().priority === "skip" }]}
                role="row"
                aria-rowindex={item().index + 2}
                aria-level={node().depth + 1}
                aria-expanded={folder() ? aria(open()) : undefined}
                aria-selected={aria(selected().has(node().key))}
                style={{ transform: `translateY(${item().index * rowHeight}px)` }}
                onClick={(e) => click(node(), e)}
                onDblClick={() => toggle(node())}
                onContextMenu={(e) => {
                  e.preventDefault();
                  if (!selected().has(node().key)) {
                    setSelected(new Set([node().key]));
                    setCursor(node().key);
                  }
                  setMenu({ x: e.clientX, y: e.clientY });
                }}
              >
                <span role="gridcell" class="file-name" style={{ "padding-left": `${node().depth * 14 + 8}px` }} title={node().key.replace(/\/$/, "")}>
                  {folder() ? (
                    <button type="button" class="file-glyph file-toggle" tabindex={-1} aria-label={open() ? "Collapse" : "Expand"} onClick={(e) => (e.stopPropagation(), toggle(node()))}>
                      {open() ? "▾" : "▸"}
                    </button>
                  ) : (
                    <span class="file-glyph" aria-hidden="true">·</span>
                  )}
                  <span class="file-label">{node().name}</span>
                </span>
                <span role="gridcell" class="cell-right">{bytes(node().size)}</span>
                <span role="gridcell" class="file-progress">
                  <ProgressBar fraction={fraction()} size="detail" label={false} name={`${node().name} progress`} />
                  <span class="progress-text num" aria-hidden="true">{progressLabel(fraction())}</span>
                </span>
                <span role="gridcell" class="cell-right">{bytes(node().done)}</span>
                <span role="gridcell">
                  {folder() ? (
                    <button
                      type="button"
                      class={["priority-chip", "priority-set-all"]}
                      title={`Set the priority of every file in ${node().name}`}
                      onClick={(e) => {
                        e.stopPropagation();
                        setSelected(new Set([node().key]));
                        setCursor(node().key);
                        const r = e.currentTarget.getBoundingClientRect();
                        setMenu({ x: r.left, y: r.bottom + 2 });
                      }}
                    >
                      Set all
                    </button>
                  ) : (
                    <span class={["priority-chip", `priority-${node().priority}`]}>{chipText[node().priority]}</span>
                  )}
                </span>
                <span role="gridcell" class="file-download-cell">
                  {!folder() && isMediaName(node().name) && (
                    <button type="button" class="file-download" tabindex={-1} disabled={!!mediaProblem(node())}
                      aria-label={`MediaInfo for ${node().name}`} title={mediaProblem(node()) || "MediaInfo"}
                      onClick={(e) => { e.stopPropagation(); inspect(node()); }}>
                      <Icon name="info" size={13} />
                    </button>
                  )}
                  {(folder() || fraction() >= 1) && (
                    <button
                      type="button"
                      class="file-download"
                      tabindex={-1}
                      disabled={!filesAvailable()}
                      aria-label={folder() ? `Download ${node().name} as a zip` : `Download ${node().name}`}
                      title={!filesAvailable() ? noFilesReason : folder() ? `Download ${node().name} as a zip` : `Download ${node().name}`}
                      onClick={(e) => {
                        e.stopPropagation();
                        if (folder()) void downloadFolder(props.hash, node().key.replace(/\/$/, ""));
                        else void downloadFile(props.hash, node().files[0]);
                      }}
                    >
                      <Icon name="download" size={12} />
                    </button>
                  )}
                </span>
              </div>
            );
          }}
        </For>
      </div>
      {menu() && <Menu label="File actions" x={menu()!.x} y={menu()!.y} items={menuItems()} onClose={() => setMenu(null)} />}
      <Show when={mediaFile()?.hash === props.hash && mediaFile()} keyed>
        {(file) => <MediaInfoDialog file={file} onClose={() => setMediaFile(null)} />}
      </Show>
    </div>
  );
}
