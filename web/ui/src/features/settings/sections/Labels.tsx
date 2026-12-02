import { createMemo, createSignal, onSettled } from "solid-js";
import { Button } from "../../../components/Button";
import { Input, Select } from "../../../components/Field";
import { api } from "../../../lib/api";
import { draftOf, inherited, type LimitDraft, limitsOf, loadShareLimits, reloadShareLimits, shareLimitSettings } from "../../../lib/limits";
import { LimitFields } from "../../limits/LimitFields";
import { live } from "../../../lib/app";
import { bit } from "../../../lib/live/store";
import type { BatchResult, Preferences, ShareLimits, ShareLimitSettings } from "../../../lib/live/protocol";
import { commitPrefs, prefs } from "../../../lib/prefs";
import { knownLabels } from "../../torrents/ContextMenu";

const colors = [
  { value: "accent", label: "Accent" }, { value: "up", label: "Cyan" },
  { value: "warn", label: "Gold" }, { value: "apps", label: "Purple" },
  { value: "error", label: "Coral" }, { value: "neutral", label: "Gray" },
] as const;
type Color = (typeof colors)[number]["value"];

export function Labels() {
  const [selected, setSelected] = createSignal("", { ownedWrite: true });
  const [name, setName] = createSignal("", { ownedWrite: true });
  const [path, setPath] = createSignal("", { ownedWrite: true });
  const [incompletePath, setIncompletePath] = createSignal("", { ownedWrite: true });
  const [color, setColor] = createSignal<Color | "">("", { ownedWrite: true });
  const [message, setMessage] = createSignal("", { ownedWrite: true });
  const [error, setError] = createSignal(false, { ownedWrite: true });
  const [busy, setBusy] = createSignal(false, { ownedWrite: true });
  const [version, setVersion] = createSignal(0, { ownedWrite: true });
  const [limits, setLimits] = createSignal<LimitDraft>(draftOf(undefined), { ownedWrite: true });
  onSettled(() => void loadShareLimits(0));
  const parsedLimits = createMemo(() => limitsOf(limits()));
  onSettled(() => live.store.subscribe((event) => {
    if (event.type === "reset" || event.added.length || event.removed.length ||
        Array.from(event.changed.values()).some((mask) => mask & bit.label)) setVersion((current) => current + 1);
  }));
  const inUse = createMemo(() => {
    live.store.rowsVersion();
    version();
    return knownLabels();
  });
  const options = createMemo(() => [...new Set([...inUse(), ...Object.keys(prefs().labelPaths ?? {}), ...Object.keys(prefs().labelColors ?? {}), ...Object.keys(shareLimitSettings()?.labels ?? {})])].sort());
  const pick = (label: string) => {
    setSelected(label);
    setName(label);
    setPath(Object.hasOwn(prefs().labelPaths ?? {}, label) ? prefs().labelPaths![label] : "");
    setIncompletePath(Object.hasOwn(prefs().labelIncomplete ?? {}, label) ? prefs().labelIncomplete![label] : "");
    setColor(Object.hasOwn(prefs().labelColors ?? {}, label) ? prefs().labelColors![label] : "");
    setLimits(draftOf(label ? shareLimitSettings()?.labels[label] : undefined));
  };
  const update = async (remove: boolean) => {
    const old = selected();
    const label = remove ? "" : name().trim();
    if (remove && !window.confirm(`Clear the label “${old}” from every torrent that uses it?`)) return;
    if (!remove && (!label || new TextEncoder().encode(label).length > 200)) {
      setError(true);
      setMessage("Enter a label of 1 to 200 bytes.");
      return;
    }
    const dir = path().trim();
    if (!remove && dir && !dir.startsWith("/")) {
      setError(true);
      setMessage("Enter an absolute save path.");
      return;
    }
    const unfinished = incompletePath().trim().replace(/(.)\/+$/, "$1");
    if (!remove && unfinished && (!unfinished.startsWith("/") || /\/\.{1,2}(\/|$)|\/\//.test(unfinished))) {
      setError(true);
      setMessage("Enter a clean absolute folder for incomplete downloads.");
      return;
    }
    const result = parsedLimits();
    if (!remove && "problems" in result) {
      setError(true);
      setMessage("Fix the share limits first.");
      return;
    }
    setBusy(true);
    setError(false);
    setMessage("");
    try {
      if (old && old !== label) {
        const result = await api<BatchResult>("torrents/actions", {
          method: "POST", body: { action: "set_label", label, selector: { filter: { label: old }, except: [] } },
        });
        if (result.failed.length) throw new Error(`${result.failed.length} torrents could not be relabelled. ${result.failed[0].fault}`);
      }
      const labelPaths = { ...prefs().labelPaths };
      const labelIncomplete = { ...prefs().labelIncomplete };
      const labelColors: NonNullable<Preferences["labelColors"]> = { ...prefs().labelColors };
      if (old) {
        delete labelIncomplete[old];
        delete labelPaths[old];
        delete labelColors[old];
      }
      const tone = color();
      const paths = label && dir ? { ...labelPaths, [label]: dir } : labelPaths;
      const palette = label && tone ? { ...labelColors, [label]: tone } : labelColors;
      if (label && unfinished) labelIncomplete[label] = unfinished;
      await commitPrefs({ labelPaths: paths, labelColors: palette, labelIncomplete });
      // Share limits move with a rename and go with a cleared label.
      const levels = await api<ShareLimitSettings>("share-limits");
      const labels: Record<string, ShareLimits> = { ...levels.labels };
      if (old) delete labels[old];
      if (label && "limits" in result && Object.keys(result.limits).length) labels[label] = result.limits;
      if (JSON.stringify(labels) !== JSON.stringify(levels.labels)) {
        await api<ShareLimitSettings>("share-limits", { method: "PUT", body: { global: { ...levels.global, ratio: undefined }, labels, minimumSeedingMinutes: levels.minimumSeedingMinutes } });
      }
      await reloadShareLimits();
      pick(label);
      setMessage(remove ? "Label cleared." : "Label saved.");
    } catch (failure) {
      setError(true);
      setMessage(failure instanceof Error ? failure.message : "The label could not be saved.");
    } finally {
      setBusy(false);
    }
  };

  return (
    <div class="settings-subsection">
      <fieldset disabled={busy()}>
        <Select label="Label" value={selected()} options={[{value: "", label: "New label preferences"}, ...options().map((value) => ({value, label: value}))]} onChange={pick} />
        <Input label="Label name" value={name()} onInput={setName} />
        <Select label="Label colour" value={color()} options={[{value: "", label: "Automatic"}, ...colors]} onChange={(value) => setColor(value as Color | "")} />
        <Input label="Default save path" value={path()} onInput={setPath} />
        <Input label="Incomplete downloads in" value={incompletePath()} placeholder="The global incomplete folder (Settings › Directories)" onInput={setIncompletePath} />
        <h3 class="settings-subtitle">Share limits</h3>
        <LimitFields draft={limits()} problems={"problems" in parsedLimits() ? (parsedLimits() as { problems: object }).problems : {}}
          inherited={inherited("")} onChange={setLimits} />
        <div class="settings-inline-actions">
          <Button onClick={() => void update(false)}>Save label</Button>
          <Button variant="danger" disabled={!selected()} onClick={() => void update(true)}>Clear label</Button>
        </div>
      </fieldset>
      {message() && <p role={error() ? "alert" : "status"} class={{ "settings-failure": error() }}>{message()}</p>}
    </div>
  );
}
