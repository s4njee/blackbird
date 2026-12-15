import { createSignal, createUniqueId, For, onSettled, Show } from "solid-js";
import { Button } from "../../../components/Button";
import { Checkbox, Input } from "../../../components/Field";
import { api, ApiError, session } from "../../../lib/api";
import { diskSpace, diskSpaceAmount, publishDiskSpace } from "../../../lib/diskSpace";
import type { DiskSpaceSettings, DiskSpaceView } from "../../../lib/live/protocol";

export function DiskSpacePanel() {
  const [config, setConfig] = createSignal<DiskSpaceSettings>();
  const [pct, setPct] = createSignal("10");
  const [gib, setGiB] = createSignal("0");
  const [folders, setFolders] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [message, setMessage] = createSignal("");
  const [error, setError] = createSignal("");
  const editor = () => session()?.user.role === "admin";
  const foldersID = createUniqueId();
  const load = (data: DiskSpaceSettings) => {
    setConfig(data); setPct(String(data.minimumPercent)); setGiB(String(data.minimumGiB)); setFolders(data.folders.join("\n"));
  };
  onSettled(() => {
    const value = diskSpace();
    if (value) load(value.settings);
    else void api<DiskSpaceView>("disk-space").then((data) => load(data.settings)).catch((e: unknown) => {
      setError(e instanceof ApiError ? e.message : "Disk space settings could not be loaded.");
    });
  });
  const save = async () => {
    const current = config();
    if (!current || busy()) return;
    setError(""); setMessage("");
    const threshold = (text: string, max: number) => /^\d+$/.test(text.trim()) && Number(text) <= max;
    if (!threshold(pct(), 99) || !threshold(gib(), 1_000_000)) {
      setError("Use whole numbers from 0–99 percent and 0–1,000,000 GiB.");
      return;
    }
    setBusy(true);
    try {
      const data = await api<DiskSpaceView>("disk-space", { method: "PUT", body: {
        ...current, minimumPercent: Number(pct()), minimumGiB: Number(gib()),
        folders: folders().split("\n").map((p) => p.trim()).filter(Boolean),
      } });
      load(data.settings); publishDiskSpace(data); setMessage("Disk space settings saved.");
    } catch (e) { setError(e instanceof ApiError ? e.message : "Disk space settings could not be saved."); }
    finally { setBusy(false); }
  };
  return <section class="settings-subsection disk-space-panel">
    <p class="settings-hint">Warn when either enabled free-space threshold is reached. Folders on the same filesystem share one warning. Warnings never pause downloads.</p>
    <Show when={config()} fallback={!error() && <p role="status">Loading disk space settings…</p>}>
      {(form) => <Show when={editor()} fallback={<p class="settings-hint">An administrator can change which locations and thresholds the server monitors.</p>}>
        <fieldset disabled={busy()}>
          <Checkbox label="Enable low disk space warnings" checked={form().enabled} onChange={(enabled) => setConfig({ ...form(), enabled })} />
          <Checkbox label="Monitor download locations automatically" checked={form().automatic} onChange={(automatic) => setConfig({ ...form(), automatic })} />
          <p class="settings-hint">Automatic locations include the download roots, the default and incomplete folders, and locations used by unfinished torrents. Only folders inside download roots can be checked.</p>
          <div class="disk-thresholds">
            <Input label="Minimum free space (%)" type="number" value={pct()} onInput={setPct} />
            <Input label="Minimum free space (GiB)" type="number" value={gib()} onInput={setGiB} />
          </div>
          <p class="settings-hint">Set either threshold to 0 to turn it off.</p>
          <label class="field-label" for={foldersID}>Additional folders (one per line)</label>
          <textarea class="disk-folders" id={foldersID} rows={3} value={folders()} onInput={(e) => setFolders(e.currentTarget.value)} />
          <Button variant="primary" onClick={() => void save()}>Save disk space settings</Button>
        </fieldset>
      </Show>}
    </Show>
    {message() && <p role="status">{message()}</p>}
    {error() && <p role="alert" class="settings-failure">{error()}</p>}
    <h3>Monitored filesystems</h3>
    <Show when={diskSpace()?.settings.enabled} fallback={<p class="settings-hint">Disk space warnings are off.</p>}>
      <Show when={diskSpace()?.checked} fallback={<p role="status">Waiting for the first space check…</p>}>
        {(at) => <p class="settings-hint">Last checked {new Date(at()).toLocaleString()}. The server checks about once a minute.</p>}
      </Show>
      <Show when={diskSpace()?.volumes.length} fallback={diskSpace()?.checked && <p class="settings-hint">No download locations are visible to the server.</p>}>
        <ul class="disk-volume-list"><For each={diskSpace()?.volumes}>
          {(volume) => <li>
            <span class="disk-volume-paths">{volume.paths.join(" · ")}</span>
            <span data-disk-status={volume.status}>{volume.status === "low" ? "Low · " : ""}{diskSpaceAmount(volume)}</span>
          </li>}
        </For></ul>
      </Show>
    </Show>
  </section>;
}
