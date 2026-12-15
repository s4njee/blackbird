import { useBeforeLeave, useParams } from "@solidjs/router";
import { createMemo, createSignal, For, onSettled } from "solid-js";
import { Button } from "../../components/Button";
import { Checkbox, Input, Select } from "../../components/Field";
import { api, ApiError } from "../../lib/api";
import { setDefaultDirectory } from "../../lib/disk";
import { href } from "../../lib/links";
import type { SettingKey, Settings, SettingsResult, SettingValue } from "../../lib/live/protocol";
import { Account } from "./sections/Account";
import { Advanced } from "./sections/Advanced";
import { AutoExtract } from "./sections/AutoExtract";
import { Directories } from "./sections/Directories";
import { DiskSpacePanel } from "./sections/DiskSpace";
import { Labels } from "./sections/Labels";
import { Tags } from "./sections/Tags";
import { Queue } from "./sections/Queue";
import { DiagnosticsPanel, SystemLogPanel } from "./sections/Support";
import { RSSPanel } from "./sections/RSS";
import { TransferScheduler } from "./sections/TransferScheduler";
import { Seeding } from "./sections/Seeding";
import { Interface } from "./sections/Interface";
import { StatusBar } from "../statusbar/StatusBar";
import { type SettingInput, validateSetting } from "./validation";
import "./settings.css";

const sections = ["General", "Connection", "Bandwidth", "Schedule", "Queue", "Seeding", "Directories", "Disk space", "AutoExtract", "RSS", "Labels", "Interface", "Advanced", "System Log", "Diagnostics"] as const;

const slug = (label: string) => label.toLowerCase().replaceAll(" ", "-");

export function SettingsPage() {
  const params = useParams<{ section?: string }>();
  const section = () => sections.find((label) => slug(label) === params.section) ?? "General";
  const [data, setData] = createSignal<Settings | undefined>(undefined, { ownedWrite: true });
  const [draft, setDraft] = createSignal<Record<string, SettingInput>>({}, { ownedWrite: true });
  const [faults, setFaults] = createSignal<Record<string, string>>({}, { ownedWrite: true });
  const [busy, setBusy] = createSignal(false, { ownedWrite: true });
  const [loadError, setLoadError] = createSignal("", { ownedWrite: true });
  const [saveError, setSaveError] = createSignal("", { ownedWrite: true });
  const [results, setResults] = createSignal<{ key: SettingKey; error?: string }[]>([], { ownedWrite: true });

  const load = () => {
    setLoadError("");
    void api<Settings>("settings").then(setData).catch((error: unknown) => {
      setLoadError(error instanceof ApiError ? error.message : "Settings could not be loaded.");
    });
  };
  const fields = () => data()?.catalogue ?? [];
  const changes = createMemo(() => fields().filter((key) => Object.hasOwn(draft(), key.id)));
  const dirty = () => changes().length > 0;
  const validation = createMemo(() => Object.fromEntries(changes().map((key) => [key.id, validateSetting(key, draft()[key.id])])));
  const editable = createMemo(() => fields().filter((key) => key.section === section().toLowerCase()));

  const discard = () => {
    setDraft({});
    setFaults({});
    setResults([]);
    setSaveError("");
  };
  useBeforeLeave((event) => {
    if (event.defaultPrevented) return;
    if (typeof event.to === "string" && /^\/settings(?:\/|$)/.test(event.to)) return;
    if (busy() || (dirty() && !window.confirm("Discard your unsaved settings changes?"))) {
      event.preventDefault();
    } else if (dirty()) {
      discard();
    }
  });
  onSettled(() => {
    load();
    const beforeUnload = (event: BeforeUnloadEvent) => {
      if (dirty() || busy()) {
        event.preventDefault();
        event.returnValue = true;
      }
    };
    window.addEventListener("beforeunload", beforeUnload);
    return () => window.removeEventListener("beforeunload", beforeUnload);
  });

  const change = (key: SettingKey, input: SettingInput) => {
    const next = { ...draft() };
    const value = validateSetting(key, input);
    if ("value" in value && value.value === data()?.values[key.id]) delete next[key.id];
    else next[key.id] = input;
    setDraft(next);
    const remaining = { ...faults() };
    delete remaining[key.id];
    setFaults(remaining);
    setResults([]);
    setSaveError("");
  };

  const save = async () => {
    if (!dirty() || busy()) return;
    const values: Record<string, SettingValue> = {};
    for (const key of changes()) {
      const checked = validation()[key.id];
      if ("error" in checked) return;
      values[key.id] = checked.value;
    }
    const submitted = changes();
    setBusy(true);
    setSaveError("");
    try {
      const result = await api<SettingsResult>("settings", { method: "PATCH", body: { values } });
      const failed = Object.fromEntries(result.failed.map((item) => [item.key, item.fault]));
      setData({ ...data(), values: result.values });
      const directory = result.values["directory.default"];
      if (Object.hasOwn(values, "directory.default") && !failed["directory.default"] && typeof directory === "string") setDefaultDirectory(directory);
      setFaults(failed);
      setDraft(Object.fromEntries(Object.entries(draft()).filter(([id]) => Object.hasOwn(failed, id))));
      setResults(submitted.map((key) => ({ key, error: failed[key.id] })));
    } catch (error) {
      setSaveError(error instanceof ApiError ? error.message : "Settings could not be saved.");
    } finally {
      setBusy(false);
    }
  };

  return (
    <div class="page">
      <div class="page-body settings-page">
        <h1>Settings</h1>
        <div class="settings-panel">
          <nav class="settings-nav" aria-label="Settings sections">
            <For each={sections}>
              {(label) => <a href={href(`/settings/${slug(label)}`)} aria-current={section() === label ? "page" : undefined}>{label}</a>}
            </For>
          </nav>
          <form class="settings-content" novalidate onSubmit={(event) => { event.preventDefault(); void save(); }}>
            <div class="settings-scroll">
              <h2>{section()}</h2>
              {section() === "General" && <Account />}
              {section() === "Advanced" && <Advanced settings={data()} />}
              {section() === "Interface" && <Interface />}
              {section() === "AutoExtract" && <AutoExtract />}
              {section() === "RSS" && <RSSPanel />}
              {section() === "Disk space" && <DiskSpacePanel />}
              {editable().length === 0 && ["Connection", "Bandwidth", "Queue", "Directories"].includes(section()) && (
                loadError() ? <div role="alert">{loadError()} <Button onClick={load}>Retry</Button></div> : <p role="status">Loading settings…</p>
              )}
              <fieldset disabled={busy()}>
                <For each={editable()} keyed={(key) => key.id}>
                  {(key) => {
                    const current = () => draft()[key().id] ?? data()?.values[key().id];
                    const error = () => {
                      const result = validation()[key().id];
                      return result && "error" in result ? result.error : faults()[key().id];
                    };
                    return (
                      <div class="settings-row">
                        <div><p class="settings-label">{key().label}</p><code class="settings-key">{key().id}</code></div>
                        <div class="settings-control">
                          {key().kind === "boolean" ? (
                            <Checkbox label={key().label} checked={current() === true} hideLabel onChange={(value) => change(key(), value)} />
                          ) : key().kind === "choice" ? (
                            <Select label={key().label} hideLabel value={String(current() ?? "")}
                              options={[{ value: "", label: "Unknown" }, ...(key().options ?? [])]}
                              onChange={(value) => change(key(), value)} />
                          ) : (
                            <Input class={key().kind === "integer" ? "settings-number" : "settings-text"} label={key().label}
                              value={String(current() ?? "")} hideLabel invalid={error()} onInput={(value) => change(key(), value)} />
                          )}
                          {(key().unit || key().hint) && <span class="settings-hint">{[key().unit, key().hint].filter(Boolean).join(" · ")}</span>}
                        </div>
                      </div>
                    );
                  }}
                </For>
              </fieldset>
              {section() === "Queue" && <Queue />}
              {section() === "Schedule" && <TransferScheduler />}
              {section() === "System Log" && <SystemLogPanel />}
              {section() === "Diagnostics" && <DiagnosticsPanel />}
              {section() === "Seeding" && <Seeding />}
              {section() === "Directories" && <Directories />}
              {section() === "Labels" && (
                <>
                  <Labels />
                  <Tags />
                </>
              )}
              {saveError() && <p role="alert" class="settings-failure">{saveError()}</p>}
              {results().length > 0 && <ul class="settings-results" aria-label="Save results" aria-live="polite">
                <For each={results()} keyed={(result) => result.key.id}>
                  {(result) => <li class={{ "settings-failure": !!result().error }}>{result().key.label} · {result().error ?? "Saved"}</li>}
                </For>
              </ul>}
            </div>
            <footer class="settings-footer">
              <Button disabled={!dirty() || busy()} onClick={discard}>Revert</Button>
              <Button type="submit" variant="primary" disabled={!dirty() || busy() || Object.values(validation()).some((result) => "error" in result)}>
                {busy() ? "Saving…" : "Save"}
              </Button>
            </footer>
          </form>
        </div>
      </div>
      <StatusBar />
    </div>
  );
}
