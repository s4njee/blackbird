import { createSignal, onSettled } from "solid-js";
import { A } from "../../lib/links";
import { Button } from "../../components/Button";
import { Checkbox, Input } from "../../components/Field";
import { toast } from "../../components/Toast";
import { live } from "../../lib/app";
import { api, ApiError } from "../../lib/api";
import type { Settings, SettingsResult } from "../../lib/live/protocol";

const keys = {
  down: "throttle.global_down.max_rate",
  up: "throttle.global_up.max_rate",
  altOn: "rstorrent.alt.enabled",
  altDown: "rstorrent.alt.down",
  altUp: "rstorrent.alt.up",
  schedule: "rstorrent.alt.schedule",
};

/** Global caps and alternative limits, from the top bar's rates (E16.3). */
export function RatesPopover(props: { onClose: () => void }) {
  let el: HTMLDivElement | undefined;
  const [values, setValues] = createSignal<Record<string, unknown> | null>(null, { ownedWrite: true });
  const [draft, setDraft] = createSignal<Record<string, unknown>>({}, { ownedWrite: true });
  const [busy, setBusy] = createSignal(false, { ownedWrite: true });

  onSettled(() => {
    api<Settings>("settings")
      .then((s) => setValues(s.values))
      .catch((e) => toast("error", e instanceof ApiError ? e.message : "Couldn't read the limits."));
    const outside = (event: PointerEvent) => {
      if (el && !el.contains(event.target as Node) && !(event.target as Element).closest?.(".rates")) props.onClose();
    };
    const escape = (event: KeyboardEvent) => event.key === "Escape" && props.onClose();
    document.addEventListener("pointerdown", outside, true);
    document.addEventListener("keydown", escape);
    return () => {
      document.removeEventListener("pointerdown", outside, true);
      document.removeEventListener("keydown", escape);
    };
  });

  const value = (key: string) => (key in draft() ? draft()[key] : values()?.[key]);
  const number = (key: string) => String(value(key) ?? "");
  const set = (key: string, v: unknown) => setDraft({ ...draft(), [key]: v });

  const save = async (changes: Record<string, unknown>) => {
    setBusy(true);
    try {
      const result = await api<SettingsResult>("settings", { method: "PATCH", body: { values: changes } });
      setValues(result.values);
      setDraft({});
      for (const failure of result.failed) toast("error", `${failure.key}: ${failure.fault}`);
    } catch (e) {
      toast("error", e instanceof ApiError ? e.message : "Couldn't save the limits.");
    } finally {
      setBusy(false);
    }
  };

  const limits = () => {
    const changes: Record<string, unknown> = {};
    for (const key of [keys.down, keys.up, keys.altDown, keys.altUp]) {
      if (key in draft()) changes[key] = Number(draft()[key]);
    }
    return changes;
  };

  return (
    <div class="popover rates-popover" role="dialog" aria-label="Speed limits" ref={(node) => (el = node)}>
      {values() === null ? (
        <p class="popover-note">Reading the limits…</p>
      ) : (
        <>
          <div class="popover-grid">
            <Input label="Download limit, KiB/s" type="number" value={number(keys.down)} onInput={(v) => set(keys.down, v)} />
            <Input label="Upload limit, KiB/s" type="number" value={number(keys.up)} onInput={(v) => set(keys.up, v)} />
            <Input label="Alternative download, KiB/s" type="number" value={number(keys.altDown)} onInput={(v) => set(keys.altDown, v)} />
            <Input label="Alternative upload, KiB/s" type="number" value={number(keys.altUp)} onInput={(v) => set(keys.altUp, v)} />
          </div>
          <p class="popover-note">0 means unlimited.</p>
          <Checkbox label="Alternative limits on" checked={(live.global()?.altLimits ?? value(keys.altOn)) === true} disabled={busy()} onChange={(on) => void save({ [keys.altOn]: on })} />
          {value(keys.schedule) && <p class="popover-note">Schedule · {String(value(keys.schedule))}</p>}
          <div class="popover-actions">
            <A href="/settings/bandwidth" class="popover-link" onClick={() => props.onClose()}>
              Bandwidth settings
            </A>
            <Button variant="primary" disabled={busy() || Object.keys(limits()).length === 0} onClick={() => void save(limits())}>
              Save
            </Button>
          </div>
        </>
      )}
    </div>
  );
}
