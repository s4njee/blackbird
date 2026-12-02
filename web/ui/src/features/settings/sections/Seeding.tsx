import { createMemo, createSignal, For, onSettled, Show } from "solid-js";
import { Button } from "../../../components/Button";
import { Input } from "../../../components/Field";
import { api, ApiError } from "../../../lib/api";
import { live } from "../../../lib/app";
import { draftOf, formatSpan, type LimitDraft, limitsOf, parseSpan, reloadShareLimits } from "../../../lib/limits";
import { href } from "../../../lib/links";
import type { AutomationPreview, ShareLimitSettings } from "../../../lib/live/protocol";
import { LimitFields } from "../../limits/LimitFields";

/** Settings › Seeding (E31.2): the global share limits and the minimum seeding time. */
export function Seeding() {
  const [saved, setSaved] = createSignal<ShareLimitSettings | null>(null, { ownedWrite: true });
  const [draft, setDraft] = createSignal<LimitDraft>(draftOf(undefined), { ownedWrite: true });
  const [minimum, setMinimum] = createSignal("", { ownedWrite: true });
  const [preview, setPreview] = createSignal<AutomationPreview | null>(null, { ownedWrite: true });
  const [message, setMessage] = createSignal("", { ownedWrite: true });
  const [failed, setFailed] = createSignal(false, { ownedWrite: true });
  const [busy, setBusy] = createSignal(false, { ownedWrite: true });

  const load = async () => {
    try {
      const levels = await api<ShareLimitSettings>("share-limits");
      setSaved(levels);
      setDraft(draftOf({ ...levels.global, ratio: undefined }));
      setMinimum(levels.minimumSeedingMinutes ? formatSpan(levels.minimumSeedingMinutes) : "");
    } catch (error) {
      setFailed(true);
      setMessage(error instanceof ApiError ? error.message : "Share limits could not be loaded.");
    }
  };
  onSettled(() => void load());

  const parsed = createMemo(() => limitsOf(draft()));
  const minimumMinutes = createMemo(() => {
    const m = parseSpan(minimum());
    return m == null || m === -1 ? 0 : m;
  });
  const minimumProblem = () => (parseSpan(minimum()) === null ? "Enter a time such as 3d or 72h, or leave it empty." : undefined);
  const proposed = (): ShareLimitSettings | null => {
    const result = parsed();
    if (!saved() || "problems" in result || minimumProblem()) return null;
    return { global: result.limits, labels: saved()!.labels, minimumSeedingMinutes: minimumMinutes() };
  };

  // What saving would do now, refreshed as the fields change.
  let timer: ReturnType<typeof setTimeout> | undefined;
  let asked = 0;
  const ask = () => {
    clearTimeout(timer);
    timer = setTimeout(() => {
      const body = proposed();
      if (!body) return;
      const mine = ++asked;
      api<AutomationPreview>("share-limits/preview", { method: "POST", body })
        .then((result) => mine === asked && setPreview(result))
        .catch(() => mine === asked && setPreview(null));
    }, 400);
  };
  onSettled(() => () => clearTimeout(timer));

  const save = async () => {
    const body = proposed();
    if (!body) return;
    setBusy(true);
    setMessage("");
    try {
      const result = await api<ShareLimitSettings>("share-limits", { method: "PUT", body });
      setSaved(result);
      setFailed(false);
      setMessage("Seeding limits saved.");
      void reloadShareLimits();
      ask();
    } catch (error) {
      setFailed(true);
      setMessage(error instanceof ApiError ? error.message : "Seeding limits could not be saved.");
    } finally {
      setBusy(false);
    }
  };

  const nameOf = (hash: string) => {
    const slot = live.store.slotOf(hash);
    return slot === undefined ? hash.slice(0, 8) : live.store.name[slot];
  };
  const actions = () => (preview()?.actions ?? []).filter((a) => a.rule === "share-limits" && !a.reason.startsWith("Share limits: the server enforces"));
  const ratio = () => saved()?.global.ratio;

  return (
    <div class="settings-subsection seeding">
      <Show when={saved()} fallback={<p role={failed() ? "alert" : "status"}>{message() || "Loading share limits…"}</p>}>
        <p class="settings-hint seeding-intro">
          These apply to every seeding torrent unless its label or the torrent sets its own (Settings › Labels, or Share limits… in the row menu).{" "}
          {ratio() !== undefined && ratio()! > 0
            ? `The global ratio, ${ratio()!.toFixed(2)}, is rtorrent's ratio group, which works even when this server isn't running.`
            : "There is no global ratio: rtorrent's ratio group is off."}{" "}
          <a href={href("/settings/queue")}>Change it in Queue.</a>
        </p>
        <fieldset disabled={busy()}>
          <LimitFields draft={draft()} problems={"problems" in parsed() ? (parsed() as { problems: object }).problems : {}} inherited={null} noRatio
            onChange={(next) => (setDraft(next), ask())} />
          <Input label="Minimum seeding time" value={minimum()} placeholder="None" invalid={minimumProblem()}
            onInput={(value) => (setMinimum(value), ask())} />
          <p class="settings-hint">No limit acts on a torrent that has seeded for less than this, whatever its level. For private trackers that require seeding for a while.</p>
          <div class="settings-inline-actions">
            <Button variant="primary" disabled={!proposed()} onClick={() => void save()}>Save seeding limits</Button>
          </div>
        </fieldset>
        {message() && <p role={failed() ? "alert" : "status"} class={{ "settings-failure": failed() }}>{message()}</p>}
        <Show when={preview()}>
          <section class="limit-preview" aria-label="What these limits would do now" aria-live="polite">
            <h3>{actions().length ? `Saving these limits would act on ${actions().length} torrent${actions().length === 1 ? "" : "s"} now` : "Saving these limits wouldn't act on anything right now"}</h3>
            <ul>
              <For each={actions().slice(0, 10)} keyed={(a) => a.reason + a.hashes[0]}>
                {(a) => (
                  <li>
                    <span class="limit-preview-name">{nameOf(a().hashes[0])}</span> {a().reason.replace(/^Share limit reached: /, "")}
                  </li>
                )}
              </For>
            </ul>
            {actions().length > 10 && <p class="settings-hint">…and {actions().length - 10} more.</p>}
          </section>
        </Show>
      </Show>
    </div>
  );
}
