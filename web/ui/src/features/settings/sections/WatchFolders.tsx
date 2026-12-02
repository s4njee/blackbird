import { createSignal, For, onSettled, Show } from "solid-js";
import { Button } from "../../../components/Button";
import { Checkbox, Input } from "../../../components/Field";
import { api, ApiError } from "../../../lib/api";
import type { WatchFolder, WatchFolders as WatchFolderList } from "../../../lib/live/protocol";
import { parseTagInput, tagProblem } from "../../../lib/tags";

interface Draft {
  key: number;
  path: string;
  label: string;
  destination: string;
  tags: string;
  start: boolean;
  delete: boolean;
}

let next = 0;
const draftOf = (f: Partial<WatchFolder> = {}): Draft => ({
  key: next++, path: f.path ?? "", label: f.label ?? "", destination: f.destination ?? "",
  tags: (f.tags ?? []).join(", "), start: f.start ?? true, delete: f.delete ?? false,
});

/** Watched folders (E31.4): .torrent and .magnet files dropped in them are added. */
export function WatchFolders() {
  const [folders, setFolders] = createSignal<Draft[]>([], { ownedWrite: true });
  const [message, setMessage] = createSignal("", { ownedWrite: true });
  const [failed, setFailed] = createSignal(false, { ownedWrite: true });
  const [busy, setBusy] = createSignal(false, { ownedWrite: true });
  const [loaded, setLoaded] = createSignal(false, { ownedWrite: true });
  onSettled(() => {
    void api<WatchFolderList>("watch-folders")
      .then((list) => (setFolders(list.folders.map(draftOf)), setLoaded(true)))
      .catch(() => (setFailed(true), setMessage("Watched folders could not be loaded.")));
  });
  const edit = (key: number, change: Partial<Draft>) => setFolders((list) => list.map((f) => (f.key === key ? { ...f, ...change } : f)));
  const save = async () => {
    const body: WatchFolderList = { folders: [] };
    for (const f of folders()) {
      const tags = parseTagInput(f.tags);
      const problem = tags.map(tagProblem).find(Boolean);
      if (problem) {
        setFailed(true);
        setMessage(`${f.path || "A watched folder"}: ${problem}`);
        return;
      }
      body.folders.push({
        path: f.path.trim(), label: f.label.trim() || undefined, destination: f.destination.trim() || undefined,
        tags: tags.length ? tags : undefined, start: f.start, delete: f.delete || undefined,
      });
    }
    setBusy(true);
    setMessage("");
    try {
      const saved = await api<WatchFolderList>("watch-folders", { method: "PUT", body });
      setFolders(saved.folders.map(draftOf));
      setFailed(false);
      setMessage("Watched folders saved.");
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
        Every 10 seconds the server adds the .torrent and .magnet files it finds in these folders, then moves each into a .added folder beside it, or deletes it. Folders must be inside a download root.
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
                <Input label="Tags" value={f().tags} placeholder="Comma-separated" onInput={(tags) => edit(f().key, { tags })} />
                <div class="watch-folder-options">
                  <Checkbox label="Start torrents when added" checked={f().start} onChange={(start) => edit(f().key, { start })} />
                  <Checkbox label="Delete files once added" checked={f().delete} onChange={(remove) => edit(f().key, { delete: remove })} />
                  <Button variant="danger" compact onClick={() => setFolders((list) => list.filter((x) => x.key !== f().key))}>
                    Stop watching
                  </Button>
                </div>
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
    </section>
  );
}
