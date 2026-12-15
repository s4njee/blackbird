import { createSignal, For, onSettled, Show } from "solid-js";
import { Button } from "../../../components/Button";
import { Checkbox, Input } from "../../../components/Field";
import { api, ApiError } from "../../../lib/api";

interface Options {
  enabled: boolean;
  directory: string;
  labels: string[] | null;
  byLabel: boolean;
  byTorrent: boolean;
}
interface Job {
  id: string;
  name: string;
  state: string;
  message?: string;
  outputs?: string[];
}
interface ExtractState {
  options: Options;
  jobs: Job[];
  zip: boolean;
  rar: boolean;
}

const states: Record<string, string> = {
  queued: "Queued", running: "Extracting", waiting: "Waiting for final move",
  done: "Extracted", failed: "Failed",
};

export function AutoExtract() {
  const [data, setData] = createSignal<ExtractState | undefined>(undefined, { ownedWrite: true });
  const [draft, setDraft] = createSignal({ enabled: false, directory: "", labels: "", byLabel: false, byTorrent: true }, { ownedWrite: true });
  const [message, setMessage] = createSignal("", { ownedWrite: true });
  const [failed, setFailed] = createSignal(false, { ownedWrite: true });
  const [busy, setBusy] = createSignal(false, { ownedWrite: true });
  const edit = (change: Partial<ReturnType<typeof draft>>) => setDraft((value) => ({ ...value, ...change }));
  const update = (value: ExtractState, populate: boolean) => {
    setData(value);
    if (populate) setDraft({ ...value.options, labels: (value.options.labels ?? []).join(", ") });
  };
  const report = (error: unknown, fallback: string) => {
    setFailed(true);
    setMessage(error instanceof ApiError ? error.message : fallback);
  };
  onSettled(() => {
    void api<ExtractState>("autoextract").then((value) => update(value, true)).catch((error) => report(error, "AutoExtract could not be loaded."));
    const timer = window.setInterval(() => {
      void api<ExtractState>("autoextract").then((value) => update(value, !data())).catch(() => {});
    }, 2000);
    return () => window.clearInterval(timer);
  });
  const save = async () => {
    setBusy(true);
    try {
      const value = draft();
      const options = { ...value, labels: value.labels.split(",").map((label) => label.trim()).filter(Boolean) };
      update(await api<ExtractState>("autoextract", { method: "PUT", body: options }), true);
      setFailed(false);
      setMessage("AutoExtract settings saved.");
    } catch (error) {
      report(error, "AutoExtract settings could not be saved.");
    } finally {
      setBusy(false);
    }
  };
  const retry = async (job: Job) => {
    try {
      await api(`autoextract/${encodeURIComponent(job.id)}/retry`, { method: "POST", body: {} });
      update(await api<ExtractState>("autoextract"), false);
      setFailed(false);
      setMessage("Extraction queued.");
    } catch (error) {
      report(error, "Extraction could not be retried.");
    }
  };
  return (
    <section class="settings-subsection watch-folders" aria-label="AutoExtract settings and jobs">
      <p class="settings-hint">Unpack ZIP and RAR archives after the final move. Original files stay in place for seeding. Manual extraction uses the same output folder.</p>
      <Show when={data()}>
        {(current) => (
          <>
            <p class="settings-hint">ZIP {current().zip ? "available" : "needs bsdtar"} · RAR {current().rar ? "available" : "needs unrar"}</p>
            <fieldset disabled={busy()}>
              <Input label="Output folder" value={draft().directory} placeholder="/downloads/extracted" onInput={(directory) => edit({ directory })} />
              <Input label="Labels to extract automatically" value={draft().labels} placeholder="All labels (comma-separated)" onInput={(labels) => edit({ labels })} />
              <Checkbox label="Extract on completion" checked={draft().enabled} onChange={(enabled) => edit({ enabled })} />
              <Checkbox label="Group by label" checked={draft().byLabel} onChange={(byLabel) => edit({ byLabel })} />
              <Checkbox label="Group by torrent" checked={draft().byTorrent} onChange={(byTorrent) => edit({ byTorrent })} />
              <Button variant="primary" onClick={() => void save()}>Save AutoExtract</Button>
            </fieldset>
            <h3>Extraction jobs</h3>
            <Show when={current().jobs.length > 0} fallback={<p class="settings-hint">No extraction jobs yet.</p>}>
              <ul class="extract-jobs">
                <For each={current().jobs} keyed={(job) => job.id}>
                  {(item) => (
                    <li id={item().id}>
                      <strong>{item().name}</strong> · {states[item().state] ?? item().state}
                      <Show when={item().message}><p>{item().message}</p></Show>
                      <For each={item().outputs ?? []}>{(output) => <p>{output}</p>}</For>
                      <Show when={item().state === "failed"}>
                        <Button compact onClick={() => void retry(item())}>Retry extraction</Button>
                      </Show>
                    </li>
                  )}
                </For>
              </ul>
            </Show>
          </>
        )}
      </Show>
      <Show when={message()}><p role={failed() ? "alert" : "status"} class={{ "settings-failure": failed() }}>{message()}</p></Show>
    </section>
  );
}
