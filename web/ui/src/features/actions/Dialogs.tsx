import { createSignal, createUniqueId, For, Match, Switch } from "solid-js";
import { Button } from "../../components/Button";
import { Checkbox } from "../../components/Field";
import { Modal } from "../../components/Modal";
import { act, filesAvailable, moveTo, noFilesReason, removeSelection } from "../../lib/actions";
import { live, selection } from "../../lib/app";
import { closeDialog, dialog, type Dialog } from "../../lib/dialogs";
import type { Targets } from "../../lib/live/protocol";
import { currentPrefs, savePrefs } from "../../lib/prefs";
import { inside } from "../../lib/disk";
import { parentOf, summary } from "../../lib/selected";
import { bytes, count } from "../../lib/table/format";
import { AddModal } from "../add/AddModal";
import { ShortcutHelp } from "../layout/ShortcutHelp";
import { LimitsDialog } from "../limits/LimitsDialog";
import { knownTags, tagProblem } from "../../lib/tags";
import { knownLabels } from "../torrents/ContextMenu";
import { PathField, pathProblem } from "./PathField";
import "./actions.css";

const plural = (n: number, one: string, many = `${one}s`) => `${count(n)} ${n === 1 ? one : many}`;

/** The open action dialog, if any. */
export function Dialogs() {
  return (
    <Switch>
      <Match when={dialog()?.kind === "recheck" && (dialog() as Extract<Dialog, { kind: "recheck" }>)}>
        {(d) => <RecheckDialog targets={d().targets} downloading={d().downloading} />}
      </Match>
      <Match when={dialog()?.kind === "remove" && (dialog() as Extract<Dialog, { kind: "remove" }>)}>
        {(d) => <RemoveDialog withData={d().withData} />}
      </Match>
      <Match when={dialog()?.kind === "shortcuts"}>
        <ShortcutHelp onClose={closeDialog} />
      </Match>
      <Match when={dialog()?.kind === "limits"}>
        <LimitsDialog />
      </Match>
      <Match when={dialog()?.kind === "tag"}>
        <TagDialog />
      </Match>
      <Match when={dialog()?.kind === "move"}>
        <MoveDialog />
      </Match>
      <Match when={dialog()?.kind === "label" && (dialog() as Extract<Dialog, { kind: "label" }>)}>
        {(d) => <LabelDialog name={d().name} />}
      </Match>
      <Match when={dialog()?.kind === "add" && (dialog() as Extract<Dialog, { kind: "add" }>)}>
        {(d) => <AddModal request={d()} />}
      </Match>
    </Switch>
  );
}

function RecheckDialog(props: { targets: Targets; downloading: number }) {
  const confirm = () => {
    closeDialog();
    void act("recheck", {}, props.targets);
  };
  return (
    <Modal
      title="Force recheck?"
      onClose={closeDialog}
      footer={
        <>
          <Button onClick={closeDialog}>Cancel</Button>
          <Button variant="primary" onClick={confirm}>Recheck</Button>
        </>
      }
    >
      <p class="dialog-text">
        Rechecking {plural(props.downloading, "downloading torrent")} pauses {props.downloading === 1 ? "it" : "them"} while {props.downloading === 1 ? "it's" : "they're"} checked.
      </p>
    </Modal>
  );
}

function RemoveDialog(props: { withData: boolean }) {
  const facts = summary();
  const [again, setAgain] = createSignal(true, { ownedWrite: true });
  const [busy, setBusy] = createSignal(false, { ownedWrite: true });
  const blocked = () => props.withData && !filesAvailable();
  const confirm = async () => {
    if (busy() || blocked()) return;
    setBusy(true);
    if (!props.withData && !again()) savePrefs({ confirmRemove: false });
    const done = await removeSelection(props.withData);
    setBusy(false);
    if (done) closeDialog();
  };
  const what = plural(facts.count, "torrent");
  return (
    <Modal
      title={props.withData ? `Remove ${what} and ${facts.count === 1 ? "its" : "their"} data?` : `Remove ${what}?`}
      onClose={closeDialog}
      footer={
        <>
          <Button onClick={closeDialog}>Cancel</Button>
          <Button variant={props.withData ? "danger" : "primary"} disabled={busy() || blocked()} onClick={confirm}>
            {props.withData ? "Remove + delete data" : "Remove"}
          </Button>
        </>
      }
    >
      <Switch>
        <Match when={props.withData}>
          <p class="dialog-text">
            This deletes {bytes(facts.size)} from disk. It can't be undone unless the server keeps a trash folder.
          </p>
          <ul class="dialog-paths num" aria-label="Data to delete">
            <For each={facts.paths}>{(path) => <li title={path}>{path}</li>}</For>
            {facts.count > facts.paths.length && <li class="dialog-more">and {count(facts.count - facts.paths.length)} more</li>}
          </ul>
          {blocked() && <p class="field-error">{noFilesReason}</p>}
        </Match>
        <Match when={!props.withData}>
          <p class="dialog-text">
            {facts.count === 1 ? "It leaves" : "They leave"} rtorrent's session; the data ({bytes(facts.size)}) stays on disk.
          </p>
          <Checkbox label="Ask before removing" checked={again()} onChange={(on) => setAgain(on)} />
        </Match>
      </Switch>
    </Modal>
  );
}

function MoveDialog() {
  const facts = summary();
  const targets = selection.targets();
  const first = facts.hashes.length ? live.store.slotOf(facts.hashes[0]) : undefined;
  const initial = first !== undefined ? parentOf(first) : "";
  const [path, setPath] = createSignal(initial, { ownedWrite: true });
  const [moveData, setMoveData] = createSignal(filesAvailable(), { ownedWrite: true });
  const [busy, setBusy] = createSignal(false, { ownedWrite: true });
  const [touched, setTouched] = createSignal(false, { ownedWrite: true });
  const roots = () => live.hello()?.roots ?? [];
  const problem = () => {
    const basic = pathProblem(path());
    if (basic || !moveData()) return basic;
    const folder = path().replace(/(.)\/+$/, "$1");
    return roots().some((root) => inside(folder, root)) ? undefined : `Data can only move inside ${roots().join(", ")}`;
  };
  const submit = async (event?: Event) => {
    event?.preventDefault();
    setTouched(true);
    if (!targets || problem() || busy()) return;
    setBusy(true);
    const ok = await moveTo(targets, path().replace(/\/+$/, "") || "/", moveData());
    setBusy(false);
    if (ok) closeDialog();
  };
  return (
    <Modal
      title={`Move ${plural(facts.count, "torrent")}`}
      onClose={closeDialog}
      footer={
        <>
          <Button onClick={closeDialog}>Cancel</Button>
          <Button variant="primary" disabled={busy() || !targets || (touched() && !!problem())} onClick={() => submit()}>
            Move
          </Button>
        </>
      }
    >
      <form class="dialog-form" onSubmit={submit}>
        <p class="dialog-text num">
          {plural(facts.count, "torrent")} · {bytes(facts.size)}
        </p>
        <PathField
          label="Destination folder"
          value={path()}
          autofocus
          invalid={touched() || (moveData() && path() !== initial) ? problem() : undefined}
          hint={moveData() && roots().length ? `Inside ${roots().join(", ")}` : undefined}
          onInput={setPath}
        />
        <div class="dialog-check">
          <Checkbox label="Move existing data" checked={moveData()} disabled={!filesAvailable()} onChange={(on) => setMoveData(on)} />
          <span class="field-hint">
            {filesAvailable()
              ? moveData()
                ? "Each torrent stops, its files move, and it starts again."
                : "Only rtorrent's directory changes; move the files yourself."
              : noFilesReason}
          </span>
        </div>
      </form>
    </Modal>
  );
}

function LabelDialog(props: { name?: string }) {
  const id = createUniqueId();
  const targets = selection.targets();
  const facts = summary();
  const paths = () => currentPrefs().labelPaths ?? {};
  const [name, setName] = createSignal(props.name ?? "", { ownedWrite: true });
  const [path, setPath] = createSignal(paths()[props.name ?? ""] ?? "", { ownedWrite: true });
  const [move, setMove] = createSignal(false, { ownedWrite: true });
  const [touched, setTouched] = createSignal(false, { ownedWrite: true });
  const nameProblem = () => {
    const n = name().trim();
    if (!n) return "Enter a label";
    if ([...n].some((c) => c.charCodeAt(0) < 32)) return "The label has control characters";
    if (n.length > 100) return "Keep labels under 100 characters";
    return undefined;
  };
  const pathError = () => (path().trim() ? pathProblem(path()) : move() ? "Enter the folder to move to" : undefined);
  const chooseName = (value: string) => {
    // Picking a label that has a default folder fills it in.
    if (path() === (paths()[name().trim()] ?? "")) setPath(paths()[value.trim()] ?? "");
    setName(value);
  };
  const submit = async (event?: Event) => {
    event?.preventDefault();
    setTouched(true);
    if (!targets || nameProblem() || pathError()) return;
    const label = name().trim();
    const folder = path().trim().replace(/(.)\/+$/, "$1");
    const saved = { ...paths() };
    if (folder) saved[label] = folder;
    else delete saved[label];
    if (JSON.stringify(saved) !== JSON.stringify(paths())) savePrefs({ labelPaths: saved });
    closeDialog();
    await act("set_label", { label }, targets);
    if (move() && folder) await moveTo(targets, folder, true);
  };
  return (
    <Modal
      title={`Label ${plural(facts.count, "torrent")}`}
      onClose={closeDialog}
      footer={
        <>
          <Button onClick={closeDialog}>Cancel</Button>
          <Button variant="primary" disabled={!targets || (touched() && !!(nameProblem() || pathError()))} onClick={() => submit()}>
            Set label
          </Button>
        </>
      }
    >
      <form class="dialog-form" onSubmit={submit}>
        <div class="field">
          <label class="field-label" for={id}>
            Label
          </label>
          <div class={["input", "input-tall", { "input-invalid": touched() && !!nameProblem() }]}>
            <input id={id} type="text" list={`${id}-labels`} value={name()} autofocus autocomplete="off" onInput={(e) => chooseName(e.currentTarget.value)} />
          </div>
          <datalist id={`${id}-labels`}>
            <For each={knownLabels()}>{(label) => <option value={label} />}</For>
          </datalist>
          {touched() && nameProblem() && <span class="field-error">{nameProblem()}</span>}
        </div>
        <PathField label="Default folder (optional)" value={path()} invalid={touched() ? pathError() : undefined} hint="New torrents with this label are saved here." onInput={setPath} />
        <div class="dialog-check">
          <Checkbox label="Move the data to this folder now" checked={move()} disabled={!filesAvailable()} onChange={(on) => setMove(on)} />
          {!filesAvailable() && <span class="field-hint">{noFilesReason}</span>}
        </div>
      </form>
    </Modal>
  );
}

/** New tag…: a name, added to every selected torrent (E29.3). */
function TagDialog() {
  const id = createUniqueId();
  const targets = selection.targets();
  const facts = summary();
  const [name, setName] = createSignal("", { ownedWrite: true });
  const [touched, setTouched] = createSignal(false, { ownedWrite: true });
  const problem = () => tagProblem(name());
  const submit = async (event?: Event) => {
    event?.preventDefault();
    setTouched(true);
    if (!targets || problem()) return;
    closeDialog();
    await act("add_tags", { tags: [name()] }, targets);
  };
  return (
    <Modal
      title={`Tag ${plural(facts.count, "torrent")}`}
      onClose={closeDialog}
      footer={
        <>
          <Button onClick={closeDialog}>Cancel</Button>
          <Button variant="primary" disabled={!targets || (touched() && !!problem())} onClick={() => submit()}>
            Add tag
          </Button>
        </>
      }
    >
      <form class="dialog-form" onSubmit={submit}>
        <div class="field">
          <label class="field-label" for={id}>
            Tag
          </label>
          <div class={["input", "input-tall", { "input-invalid": touched() && !!problem() }]}>
            <input id={id} type="text" list={`${id}-tags`} value={name()} autofocus autocomplete="off" onInput={(e) => (setName(e.currentTarget.value), setTouched(true))} />
          </div>
          <datalist id={`${id}-tags`}>
            <For each={knownTags()}>{(tag) => <option value={tag} />}</For>
          </datalist>
          {touched() && problem() && <span class="field-error">{problem()}</span>}
          <span class="field-hint">A torrent can have up to 32 tags, alongside its one label.</span>
        </div>
      </form>
    </Modal>
  );
}
