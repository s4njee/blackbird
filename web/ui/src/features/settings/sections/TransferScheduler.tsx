import { createSignal, For, onCleanup, onSettled, Show } from "solid-js";
import { Button } from "../../../components/Button";
import { Checkbox, Input, Select } from "../../../components/Field";
import { api, ApiError } from "../../../lib/api";
import type { TransferRateProfile, TransferSchedule, TransferScheduleStatus } from "../../../lib/live/protocol";

export type TransferMode = TransferScheduleStatus["active"];
const modes: { value: TransferMode; label: string; symbol: string }[] = [
  { value: "legacy", label: "Existing schedule", symbol: "·" },
  { value: "normal", label: "Normal", symbol: "N" },
  { value: "alternative", label: "Alternative limits", symbol: "L" },
  { value: "seed", label: "Seeding only", symbol: "S" },
  { value: "pause", label: "Pause all", symbol: "P" },
  { value: "limit1", label: "Limited 1", symbol: "1" },
  { value: "limit2", label: "Limited 2", symbol: "2" },
  { value: "limit3", label: "Limited 3", symbol: "3" },
];
const profileIds = ["limit1", "limit2", "limit3"];
const slots = [0, 1, 2];
const profileAt = (profiles: TransferRateProfile[] | undefined, index: number): TransferRateProfile =>
  profiles?.[index] ?? { name: `Limited ${index + 1}`, downKiB: 0, upKiB: 0 };
const label = (mode: TransferMode, profiles?: TransferRateProfile[]) => {
  const index = profileIds.indexOf(mode);
  return index < 0 ? modes.find((item) => item.value === mode)?.label ?? mode : profileAt(profiles, index).name;
};
const days = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const clock = (hour: number) => `${String(hour).padStart(2, "0")}:00`;
const hourOptions = Array.from({ length: 25 }, (_, i) => ({ value: String(i), label: clock(i) }));

/** Applies one time block to all selected weekdays, including overnight wrap. */
export function applyTransferRange(
  input: TransferSchedule["hours"], days: number[], start: number, end: number, mode: TransferMode,
): TransferSchedule["hours"] {
  const next = [...input] as TransferSchedule["hours"];
  if (!Number.isInteger(start) || !Number.isInteger(end) || start < 0 || start >= 24 || end < 0 || end > 24 || start === end) return next;
  const length = end > start ? end - start : 24 - start + end;
  for (const day of days) {
    if (!Number.isInteger(day) || day < 0 || day >= 7) continue;
    for (let offset = 0; offset < length; offset++) next[(day * 24 + start + offset) % 168] = mode;
  }
  return next;
}

export function TransferScheduler() {
  const [schedule, setSchedule] = createSignal<TransferSchedule | undefined>(undefined, { ownedWrite: true });
  const [status, setStatus] = createSignal<TransferScheduleStatus | undefined>(undefined, { ownedWrite: true });
  const [selectedDays, setDays] = createSignal([0, 1, 2, 3, 4], { ownedWrite: true });
  const [start, setStart] = createSignal(9, { ownedWrite: true });
  const [end, setEnd] = createSignal(17, { ownedWrite: true });
  const [mode, setMode] = createSignal<TransferMode>("seed", { ownedWrite: true });
  const [dirty, setDirty] = createSignal(false, { ownedWrite: true });
  const [busy, setBusy] = createSignal(false, { ownedWrite: true });
  const [message, setMessage] = createSignal("", { ownedWrite: true });
  const [error, setError] = createSignal(false, { ownedWrite: true });
  let anchor: { day: number; hour: number } | undefined;
  let timer: ReturnType<typeof setInterval> | undefined;
  const load = async (initial: boolean) => {
    try {
      const saved = await api<TransferScheduleStatus>("transfer-schedule");
      setStatus(saved);
      if (initial) setSchedule(saved.schedule);
    } catch (e) {
      if (initial) {
        setError(true);
        setMessage(e instanceof ApiError ? e.message : "Could not load the transfer schedule.");
      }
    }
  };
  const endDrag = () => { anchor = undefined; };
  onSettled(() => {
    void load(true);
    window.addEventListener("pointerup", endDrag);
    window.addEventListener("pointercancel", endDrag);
    timer = setInterval(() => void load(false), 20_000);
  });
  onCleanup(() => {
    window.removeEventListener("pointerup", endDrag);
    window.removeEventListener("pointercancel", endDrag);
    clearInterval(timer);
  });

  const update = (change: Partial<TransferSchedule>) => {
    setSchedule((existing) => existing && { ...existing, ...change });
    setDirty(true);
    setMessage("");
  };
  const editProfile = (index: number, changes: Partial<TransferRateProfile>) => {
    const before = schedule()?.profiles;
    update({ profiles: slots.map((i) => ({ ...profileAt(before, i), ...(i === index ? changes : {}) })) });
  };
  const apply = () => {
    const draft = schedule();
    if (!draft || !selectedDays().length || start() === end()) return;
    update({ hours: applyTransferRange(draft.hours, selectedDays(), start(), end(), mode()) });
    setError(false);
    setMessage("Mode applied to the selection. Save the schedule to activate the change.");
  };
  const save = async () => {
    const draft = schedule();
    if (!draft) return;
    if (draft.profiles?.some((profile) => [profile.downKiB, profile.upKiB].some((rate) => !Number.isInteger(rate) || rate < 0 || rate > 1_000_000_000))) {
      setError(true);
      setMessage("Enter whole, non-negative rates. Use 0 for unlimited.");
      return;
    }
    setBusy(true);
    try {
      const next = await api<TransferScheduleStatus>("transfer-schedule", { method: "PUT", body: draft });
      setSchedule(next.schedule);
      setStatus(next);
      setDirty(false);
      setError(false);
      setMessage("Transfer schedule saved.");
    } catch (e) {
      setError(true);
      setMessage(e instanceof ApiError ? e.message : "Could not save the transfer schedule.");
    } finally {
      setBusy(false);
    }
  };
  const selectGrid = (day: number, hour: number) => {
    if (!anchor) return;
    const first = Math.min(day, anchor.day);
    setDays(Array.from({ length: Math.abs(day - anchor.day) + 1 }, (_, i) => first + i));
    setStart(Math.min(hour, anchor.hour));
    setEnd(Math.max(hour, anchor.hour) + 1);
  };
  const includesHour = (day: number, hour: number) => end() >= start()
    ? selectedDays().includes(day) && hour >= start() && hour < end()
    : (selectedDays().includes(day) && hour >= start()) || (selectedDays().includes((day + 6) % 7) && hour < end());
  const next = () => {
    const value = status();
    if (!value?.nextAt || !value.nextMode) return "";
    return `${new Date(value.nextAt).toLocaleString(undefined, { timeZone: value.schedule.timezone, weekday: "short", hour: "numeric", minute: "2-digit" })} · ${label(value.nextMode, value.schedule.profiles)}`;
  };

  return <section class="settings-subsection transfer-scheduler" aria-labelledby="weekly-transfers">
    <h3 id="weekly-transfers">Weekly transfer schedule</h3>
    <p class="settings-hint">Drag across the week or choose weekdays and a start and end time. Apply a mode to the whole selection at once.</p>
    <Show when={schedule()} fallback={!message() && <p role="status">Loading transfer schedule…</p>}>
      {(draft) => <fieldset disabled={busy()}>
        <Checkbox label="Enable weekly transfer schedule" checked={draft().enabled} onChange={(enabled) => update({ enabled })} />
        <Input label="Time zone" value={draft().timezone} placeholder="America/Chicago" onInput={(timezone) => update({ timezone })} />
        <p class="settings-hint">Saved schedule {status()?.schedule.enabled ? `active mode · ${label(status()!.active, status()?.schedule.profiles)}${next() ? ` · Next ${next()}` : " · No upcoming mode change"}` : "off"}</p>
        <div class="transfer-week-scroll">
          <div class="transfer-week" aria-label="Weekly schedule preview">
            <span />
            <For each={hourOptions.slice(0, 24)}>
              {(hour, index) => <span class="transfer-hour-tick">{index() % 3 ? "" : hour.value}</span>}
            </For>
            <For each={days}>
              {(day, dayIndex) => <>
                <span class="transfer-day">{day.slice(0, 3)}</span>
                <For each={hourOptions.slice(0, 24)}>
                  {(hour, i) => {
                    const at = () => draft().hours[dayIndex() * 24 + i()];
                    const title = () => `${day} ${hour.label} · ${label(at(), draft().profiles)}`;
                    return <button type="button" class="transfer-hour" data-mode={at()} title={title()} aria-label={title()}
                      aria-pressed={includesHour(dayIndex(), i()) ? "true" : "false"} tabindex={-1}
                      onPointerDown={(event) => {
                        if (event.button !== 0) return;
                        anchor = { day: dayIndex(), hour: i() };
                        selectGrid(dayIndex(), i());
                      }}
                      onPointerEnter={(event) => { if (event.buttons === 1) selectGrid(dayIndex(), i()); }}
                      onClick={(event) => {
                        if (event.detail === 0) {
                          setDays([dayIndex()]); setStart(i()); setEnd(i() + 1);
                        }
                      }}>{modes.find((item) => item.value === at())?.symbol}</button>;
                  }}
                </For>
              </>}
            </For>
          </div>
        </div>
        <div class="transfer-range-days" role="group" aria-label="Days in selection">
          <For each={days}>
            {(day, i) => <Checkbox label={day.slice(0, 3)} checked={selectedDays().includes(i())}
              onChange={(checked) => setDays((old) => checked ? [...old, i()] : old.filter((d) => d !== i()))} />}
          </For>
        </div>
        <div class="transfer-range-fields">
          <Select label="Start" value={String(start())} options={hourOptions.slice(0, 24)} onChange={(v) => setStart(Number(v))} />
          <Select label="End (exclusive)" value={String(end())} options={hourOptions} onChange={(v) => setEnd(Number(v))} />
          <Select label="Transfer mode" value={mode()} options={modes.map((item) => ({ value: item.value, label: label(item.value, draft().profiles) }))} onChange={(v) => setMode(v as TransferMode)} />
        </div>
        <p class="settings-hint">
          {selectedDays().length} selected {selectedDays().length === 1 ? "day" : "days"} · {clock(start())}–{clock(end())}{end() < start() ? " (overnight)" : ""}
        </p>
        <div class="settings-inline-actions">
          <Button disabled={!selectedDays().length || start() === end()} onClick={apply}>Apply mode to range</Button>
          <Button variant="primary" disabled={!dirty()} onClick={() => void save()}>Save transfer schedule</Button>
        </div>
        <details class="transfer-profiles">
          <summary>Edit named rate profiles</summary>
          <p class="settings-hint">Rates apply to the entire daemon. Use 0 for unlimited.</p>
          <For each={slots}>
            {(index) => {
              const profile = () => profileAt(draft().profiles, index);
              return <div class="transfer-range-fields">
                <Input label={`Profile ${index + 1} name`} value={profile().name} onInput={(name) => editProfile(index, { name })} />
                <Input label="Download limit (KiB/s)" type="number" value={String(profile().downKiB)} onInput={(value) => editProfile(index, { downKiB: Number(value) })} />
                <Input label="Upload limit (KiB/s)" type="number" value={String(profile().upKiB)} onInput={(value) => editProfile(index, { upKiB: Number(value) })} />
              </div>;
            }}
          </For>
        </details>
      </fieldset>}
    </Show>
    <p class="settings-hint">N Normal · L Alternative limits · S Seeding only · P Pause all · 1–3 Named rate profiles · · Existing bandwidth schedule</p>
    {message() && <p role={error() ? "alert" : "status"} class={{ "settings-failure": error() }}>{message()}</p>}
  </section>;
}
