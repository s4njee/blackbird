import { createSignal, For, onCleanup, onSettled, Show } from "solid-js";
import { Button } from "../../../components/Button";
import { Checkbox, Input } from "../../../components/Field";
import { api, ApiError } from "../../../lib/api";
import type { WatchFolder, WatchHistory, WatchImport, WatchRoute, WatchFolders as WatchFolderList } from "../../../lib/live/protocol";
import { parseTagInput, tagProblem } from "../../../lib/tags";

interface Draft {
  key: number;
  path: string;
  label: string;
  destination: string;
  tags: string;
  recursive: boolean;
  mirrorPath: boolean;
  labelFromPath: boolean;
  completedDestination: string;
  example: string;
  preview?: string;
  start: boolean;
  delete: boolean;
}

let next = 0;
const draftOf = (f: Partial<WatchFolder> = {}): Draft => ({
  key: next++, path: f.path ?? "", label: f.label ?? "", destination: f.destination ?? "",
  recursive: f.recursive ?? false, mirrorPath: f.mirrorPath ?? false, labelFromPath: f.labelFromPath ?? false,
  completedDestination: f.completedDestination ?? "", example: "",
  tags: (f.tags ?? []).join(", "), start: f.start ?? true, delete: f.delete ?? false,
});

const toFolder = (f: Draft): WatchFolder => {
  const tags = parseTagInput(f.tags);
  const problem = tags.map(tagProblem).find(Boolean);
  if (problem) throw new Error(`${f.path || "A watched folder"}: ${problem}`);
  return {
    path: f.path.trim(), label: f.label.trim() || undefined, destination: f.destination.trim() || undefined,
    tags: tags.length ? tags : undefined, start: f.start, delete: f.delete || undefined,
    recursive: f.recursive || undefined, mirrorPath: f.mirrorPath || undefined,
    labelFromPath: f.labelFromPath || undefined, completedDestination: f.completedDestination.trim() || undefined,
  };
};

/** Watched folders (E31.4): .torrent and .magnet files dropped in them are added. */
export function WatchFolders() {
  const [folders, setFolders] = createSignal<Draft[]>([], { ownedWrite: true });
  const [message, setMessage] = createSignal("", { ownedWrite: true });
  const [failed, setFailed] = createSignal(false, { ownedWrite: true });
  const [busy, setBusy] = createSignal(false, { ownedWrite: true });
  const [loaded, setLoaded] = createSignal(false, { ownedWrite: true });
  const [history, setHistory] = createSignal<WatchImport[]>([], { ownedWrite: true });
  const [historyError, setHistoryError] = createSignal(false, { ownedWrite: true });
  const loadHistory = () => void api<WatchHistory>("watch-folders/history")
    .then(({ imports }) => { setHistory(imports); setHistoryError(false); })
    .catch(() => setHistoryError(true));
  let timer: ReturnType<typeof setInterval> | undefined;
  onCleanup(() => clearInterval(timer));
  onSettled(() => {
    loadHistory();
    timer = setInterval(loadHistory, 10_000);
    void api<WatchFolderList>("watch-folders")
      .then((list) => (setFolders(list.folders.map(draftOf)), setLoaded(true)))
      .catch(() => (setFailed(true), setMessage("Watched folders could not be loaded.")));
  });
  const edit = (key: number, change: Partial<Draft>) => setFolders((list) => list.map((f) => (f.key === key ? { ...f, preview: undefined, ...change } : f)));
  const preview = async (f: Draft) => {
    let message: string;
    try {
      const route = await api<WatchRoute>("watch-folders/preview", {
        method: "POST", body: {
          folder: toFolder(f),
          relativePath: f.example.trim() || (f.recursive ? "TV/Series/example.torrent" : "example.torrent"),
        },
      });
      message = `Download to ${route.destination || "rTorrent default"}${route.completedDestination ? ` · Move to ${route.completedDestination} when complete` : ""} · Label ${route.label || "none"}`;
    } catch (error) {
      message = error instanceof Error ? error.message : "Preview could not be calculated.";
    }
    setFolders((list) => list.map((draft) => draft === f ? { ...draft, preview: message } : draft));
  };
  const save = async () => {
    let body: WatchFolderList;
    try {
      body = { folders: folders().map(toFolder) };
    } catch (error) {
      setFailed(true);
      setMessage(error instanceof Error ? error.message : "Check the watched folder settings.");
      return;
    }
    setBusy(true);
    setMessage("");
    try {
      const saved = await api<WatchFolderList>("watch-folders", { method: "PUT", body });
      setFolders(saved.folders.map(draftOf));
      setFailed(false);
      setMessage("Watched folders saved.");
      loadHistory();
    } catch (error) {
      setFailed(true);
      setMessage(error instanceof ApiError ? error.message : "Watched folders could not be saved.");
    } finally {
      setBusy(false);
    }
  };
  return (
    <section class="settings-subsection watch-folders" aria-labelledby="watched-folders">
      <h3 id="watched-folders">Watched folders</h3>
      <p class="settings-hint">
        The server imports .torrent and .magnet files from these folders. Confirmed drops go into .added unless you choose to delete them. Watch folders must be inside a download root.
      </p>
      <Show when={loaded()}>
        <fieldset disabled={busy()}>
          <For each={folders()} keyed={(f) => f.key}>
            {(f, i) => (
              <fieldset class="watch-folder">
                <legend>Watched folder {i() + 1}</legend>
                <Input label="Folder" value={f().path} placeholder="/downloads/watch" onInput={(path) => edit(f().key, { path })} />
                <Input label="Label" value={f().label} placeholder="None" onInput={(label) => edit(f().key, { label })} />
                <Input label="Destination" value={f().destination} placeholder="Default folder" onInput={(destination) => edit(f().key, { destination })} />
                <Input label="Move completed downloads to" value={f().completedDestination} placeholder="No per-folder override" onInput={(completedDestination) => edit(f().key, { completedDestination })} />
                <Input label="Tags" value={f().tags} placeholder="Comma-separated" onInput={(tags) => edit(f().key, { tags })} />
                <div class="watch-folder-options">
                  <Checkbox label="Watch subfolders" checked={f().recursive} onChange={(recursive) => edit(f().key, recursive ? { recursive } : { recursive, mirrorPath: false, labelFromPath: false })} />
                  <Show when={f().recursive}>
                    <Checkbox label="Mirror subfolder paths" checked={f().mirrorPath} onChange={(mirrorPath) => edit(f().key, { mirrorPath })} />
                    <Checkbox label="Use the subfolder path as the label when none is set" checked={f().labelFromPath} onChange={(labelFromPath) => edit(f().key, { labelFromPath })} />
                  </Show>
                  <Checkbox label="Start torrents when added" checked={f().start} onChange={(start) => edit(f().key, { start })} />
                  <Checkbox label="Delete files once added" checked={f().delete} onChange={(remove) => edit(f().key, { delete: remove })} />
                  <Button variant="danger" compact onClick={() => setFolders((list) => list.filter((x) => x.key !== f().key))}>
                    Stop watching
                  </Button>
                </div>
                <Input label="Example dropped file (relative path)" value={f().example} placeholder={f().recursive ? "TV/Series/example.torrent" : "example.torrent"} onInput={(example) => edit(f().key, { example })} />
                <Button compact onClick={() => void preview(f())}>Preview routing</Button>
                <Show when={f().preview}><p role="status" class="settings-hint">{f().preview}</p></Show>
              </fieldset>
            )}
          </For>
          <div class="settings-inline-actions">
            <Button onClick={() => setFolders((list) => [...list, draftOf()])}>Add a watched folder</Button>
            <Button variant="primary" onClick={() => void save()}>Save watched folders</Button>
          </div>
        </fieldset>
      </Show>
      {message() && <p role={failed() ? "alert" : "status"} class={{ "settings-failure": failed() }}>{message()}</p>}
      <h4>Import history</h4>
      <Show when={!historyError()} fallback={<p class="settings-hint">Import history could not be loaded.</p>}>
        <Show when={history().length} fallback={<p class="settings-hint">No drops yet.</p>}>
          <For each={[...new Set(history().map((entry) => entry.folder))]}>
            {(folder) => <details open={true}>
              <summary>{folder}</summary>
              <ul>
                <For each={history().filter((entry) => entry.folder === folder).slice(0, 20)}>
                  {(entry) => <li>
                    <time datetime={entry.at}>{new Date(entry.at).toLocaleString()}</time>
                    {" · "}{entry.status}{" · "}{entry.file === "." ? "Watch folder" : entry.file}{" — "}{entry.message}
                    {entry.destination && <div class="settings-hint">{entry.destination}{entry.completedDestination ? ` → ${entry.completedDestination}` : ""}{entry.label ? ` · ${entry.label}` : ""}</div>}
                  </li>}
                </For>
              </ul>
            </details>}
          </For>
        </Show>
      </Show>
    </section>
  );
}
