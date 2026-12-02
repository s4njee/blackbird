import { createMemo, createSignal, onSettled } from "solid-js";
import { Button } from "../../../components/Button";
import { Input, Select } from "../../../components/Field";
import { api } from "../../../lib/api";
import { live } from "../../../lib/app";
import { bit } from "../../../lib/live/store";
import type { BatchResult, Preferences } from "../../../lib/live/protocol";
import { commitPrefs, prefs } from "../../../lib/prefs";
import { knownTags, tagProblem } from "../../../lib/tags";

const colors = [
  { value: "accent", label: "Accent" }, { value: "up", label: "Cyan" },
  { value: "warn", label: "Gold" }, { value: "apps", label: "Purple" },
  { value: "error", label: "Coral" }, { value: "neutral", label: "Gray" },
] as const;
type Color = (typeof colors)[number]["value"];

async function onEveryTorrentWith(tag: string, action: "add_tags" | "remove_tags", tags: string[]) {
  const result = await api<BatchResult>("torrents/actions", { method: "POST", body: { action, tags, selector: { filter: { tag }, except: [] } } });
  if (result.failed.length) throw new Error(`${result.failed.length} torrents could not be changed. ${result.failed[0].fault}`);
}

/** Settings › Labels › Tags: rename, delete and recolour tags (E29.3). */
export function Tags() {
  const [selected, setSelected] = createSignal("", { ownedWrite: true });
  const [name, setName] = createSignal("", { ownedWrite: true });
  const [color, setColor] = createSignal<Color | "">("", { ownedWrite: true });
  const [message, setMessage] = createSignal("", { ownedWrite: true });
  const [error, setError] = createSignal(false, { ownedWrite: true });
  const [busy, setBusy] = createSignal(false, { ownedWrite: true });
  const [version, setVersion] = createSignal(0, { ownedWrite: true });
  onSettled(() => live.store.subscribe((event) => {
    if (event.type === "reset" || event.added.length || event.removed.length ||
        Array.from(event.changed.values()).some((mask) => mask & bit.tags)) setVersion((n) => n + 1);
  }));
  const inUse = createMemo(() => {
    live.store.rowsVersion();
    version();
    return knownTags();
  });
  const options = createMemo(() => [...new Set([...inUse(), ...Object.keys(prefs().tagColors ?? {})])].sort((a, b) => a.toLowerCase().localeCompare(b.toLowerCase())));
  const pick = (tag: string) => {
    setSelected(tag);
    setName(tag);
    setColor(Object.hasOwn(prefs().tagColors ?? {}, tag) ? prefs().tagColors![tag] : "");
    setMessage("");
  };
  const save = async (remove: boolean) => {
    const old = selected();
    const tag = name().trim();
    if (remove && !window.confirm(`Remove the tag “${old}” from every torrent that has it?`)) return;
    const problem = remove ? undefined : tagProblem(tag);
    if (problem) {
      setError(true);
      setMessage(problem);
      return;
    }
    setBusy(true);
    setError(false);
    setMessage("");
    try {
      if (old && (remove || old !== tag)) {
        // Rename: add the new tag where the old one is, then take the old one off.
        if (!remove) await onEveryTorrentWith(old, "add_tags", [tag]);
        await onEveryTorrentWith(old, "remove_tags", [old]);
      }
      const palette: NonNullable<Preferences["tagColors"]> = { ...prefs().tagColors };
      if (old) delete palette[old];
      if (!remove && color()) palette[tag] = color() as Color;
      await commitPrefs({ tagColors: palette });
      pick(remove ? "" : tag);
      setMessage(remove ? "Tag removed." : old && old !== tag ? "Tag renamed." : "Tag saved.");
    } catch (failure) {
      setError(true);
      setMessage(failure instanceof Error ? failure.message : "The tag could not be saved.");
    } finally {
      setBusy(false);
    }
  };

  return (
    <div class="settings-subsection">
      <h3 class="settings-subtitle">Tags</h3>
      <fieldset disabled={busy()}>
        <Select label="Tag" value={selected()} options={[{ value: "", label: "Choose a tag" }, ...options().map((value) => ({ value, label: value }))]} onChange={pick} />
        <Input label="Tag name" value={name()} onInput={setName} />
        <Select label="Tag colour" value={color()} options={[{ value: "", label: "Automatic" }, ...colors]} onChange={(value) => setColor(value as Color | "")} />
        <div class="settings-inline-actions">
          <Button disabled={!name().trim()} onClick={() => void save(false)}>{selected() && selected() !== name().trim() ? "Rename tag" : "Save tag"}</Button>
          <Button variant="danger" disabled={!selected()} onClick={() => void save(true)}>Remove tag</Button>
        </div>
      </fieldset>
      {message() && <p role={error() ? "alert" : "status"} class={{ "settings-failure": error() }}>{message()}</p>}
    </div>
  );
}
