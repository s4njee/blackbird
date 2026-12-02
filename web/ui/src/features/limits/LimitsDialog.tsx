import { createMemo, createSignal, onSettled, Show } from "solid-js";
import { Button } from "../../components/Button";
import { Modal } from "../../components/Modal";
import { act } from "../../lib/actions";
import { api } from "../../lib/api";
import { live, selection } from "../../lib/app";
import { closeDialog } from "../../lib/dialogs";
import { actionLabels, draftOf, inherited, type LimitDraft, limitsOf, limitText, ownLimits, reloadShareLimits, shareLimitsVersion, sourceText } from "../../lib/limits";
import type { TorrentShareLimits } from "../../lib/live/protocol";
import { count } from "../../lib/table/format";
import { LimitFields } from "./LimitFields";

/** Share limits… (E31.2): the selected torrents' own limits, with what they inherit. */
export function LimitsDialog() {
  const targets = selection.targets();
  const hashes = selection.selectedHashes();
  const labels = [...new Set(hashes.map((hash) => {
    const slot = live.store.slotOf(hash);
    return slot === undefined ? "" : live.store.labelOf(slot);
  }))];
  const sameLabel = labels.length === 1;
  const [draft, setDraft] = createSignal<LimitDraft>(draftOf(undefined), { ownedWrite: true });
  const [mixed, setMixed] = createSignal(false, { ownedWrite: true });
  const [inForce, setInForce] = createSignal<TorrentShareLimits | null>(null, { ownedWrite: true });
  const [ready, setReady] = createSignal(false, { ownedWrite: true });

  onSettled(() => {
    void reloadShareLimits().then(() => {
      const owns = hashes.map((hash) => JSON.stringify(ownLimits(hash) ?? {}));
      const allSame = owns.every((own) => own === owns[0]);
      setMixed(!allSame);
      setDraft(draftOf(allSame ? ownLimits(hashes[0]) : undefined));
      setReady(true);
    });
    if (hashes.length === 1) {
      void api<TorrentShareLimits>(`torrents/${hashes[0]}/share-limits`).then(setInForce).catch(() => undefined);
    }
  });

  const parsed = createMemo(() => limitsOf(draft()));
  const fallback = createMemo(() => {
    shareLimitsVersion();
    return { ...inherited(sameLabel ? labels[0] : ""), label: sameLabel ? labels[0] : undefined };
  });
  const save = async (clear = false) => {
    const result = parsed();
    if (!targets || (!clear && "problems" in result)) return;
    closeDialog();
    await act("set_limits", { limits: clear ? null : (result as { limits: object }).limits }, targets);
    void reloadShareLimits();
  };
  const effective = () => inForce()?.effective;

  return (
    <Modal
      title={hashes.length === 1 ? "Share limits" : `Share limits for ${count(hashes.length)} torrents`}
      onClose={closeDialog}
      footer={
        <>
          <Button onClick={() => void save(true)} disabled={!targets}>Clear own limits</Button>
          <Button onClick={closeDialog}>Cancel</Button>
          <Button variant="primary" disabled={!targets || !ready() || "problems" in parsed()} onClick={() => void save()}>Save</Button>
        </>
      }
    >
      <form class="dialog-form limits-dialog" onSubmit={(event) => (event.preventDefault(), void save())}>
        {hashes.length === 1 && (
          <p class="limits-target">
            {(() => {
              const slot = live.store.slotOf(hashes[0]);
              return slot === undefined ? hashes[0] : live.store.name[slot];
            })()}
            {sameLabel && labels[0] ? ` · label “${labels[0]}”` : ""}
          </p>
        )}
        <Show when={effective()}>
          {(e) => (
            <dl class="limits-in-force" aria-label="Limits in force">
              <div><dt>Ratio</dt><dd>{limitText("ratio", e().ratio, e().label)}</dd></div>
              <div><dt>Seeding time</dt><dd>{limitText("seeding", e().seedingMinutes, e().label)}</dd></div>
              <div><dt>Inactive</dt><dd>{limitText("inactive", e().inactiveMinutes, e().label)}</dd></div>
              <div><dt>Then</dt><dd>{actionLabels[e().action.value]} ({sourceText(e().action.from, e().label)})</dd></div>
            </dl>
          )}
        </Show>
        {!sameLabel && <p class="field-hint">These torrents have different labels; each inherits from its own label where a field is empty.</p>}
        {mixed() && <p class="field-hint">These torrents have different limits of their own. Saving gives them all the values below.</p>}
        <LimitFields draft={draft()} problems={"problems" in parsed() ? (parsed() as { problems: object }).problems : {}} inherited={fallback()} onChange={setDraft} />
      </form>
    </Modal>
  );
}
