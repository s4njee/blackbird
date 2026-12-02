import { createMemo, createSignal, createUniqueId, For, onSettled } from "solid-js";
import { Button } from "../../components/Button";
import { Checkbox, SegmentedControl, Select } from "../../components/Field";
import { Modal } from "../../components/Modal";
import { Tooltip } from "../../components/Tooltip";
import { toast } from "../../components/Toast";
import { api, ApiError, upload } from "../../lib/api";
import { actionsAvailable } from "../../lib/actions";
import { closeDialog, onAddChange, type AddMode, type Dialog } from "../../lib/dialogs";
import { defaultDirectory } from "../../lib/disk";
import type { AddOptions, AddResult, Settings } from "../../lib/live/protocol";
import { currentPrefs } from "../../lib/prefs";
import { bytes, count } from "../../lib/table/format";
import { PathField, pathProblem } from "../actions/PathField";
import { knownLabels } from "../torrents/ContextMenu";
import { knownTags, maxTags, parseTagInput, tagProblem } from "../../lib/tags";
import "./add.css";

const maxTorrentBytes = 10 * 1024 * 1024;
const newLabel = "\u0000new";

/** Why a link line can't be added, or undefined if it looks right (frame 1c rules). */
export function lineProblem(line: string): string | undefined {
  const text = line.trim();
  if (/^magnet:\?/i.test(text)) {
    return /[?&]xt=urn:(btih:([0-9a-f]{40}|[a-z2-7]{32})|btmh:[0-9a-f]+)(&|$)/i.test(text) ? undefined : "magnet link without a BitTorrent info hash (xt=urn:btih:…)";
  }
  if (/^https?:\/\/[^\s/]+\/\S*$/i.test(text)) return undefined;
  return "not a magnet link or http(s) .torrent URL";
}

export function fileProblem(file: File): string | undefined {
  if (!/\.torrent$/i.test(file.name)) return "not a .torrent file";
  if (file.size > maxTorrentBytes) return `larger than ${bytes(maxTorrentBytes)}`;
  if (file.size === 0) return "empty file";
  return undefined;
}

interface Outcome {
  source: string;
  kind: "added" | "duplicate" | "error";
  text: string;
}

function outcomes(result: AddResult): Outcome[] {
  return [
    ...result.accepted.map((source) => ({ source, kind: "added" as const, text: "added" })),
    ...result.failed.map((f) => ({ source: f.source, kind: f.fault.startsWith("already added") ? ("duplicate" as const) : ("error" as const), text: f.fault })),
  ];
}

/** Frame 1c: magnet links or .torrent files, where to save them, and how to start. */
export function AddModal(props: { request: Extract<Dialog, { kind: "add" }> }) {
  const textId = createUniqueId();
  const [mode, setMode] = createSignal<AddMode>(props.request.mode, { ownedWrite: true });
  const [text, setText] = createSignal(props.request.uris ?? "", { ownedWrite: true });
  const [files, setFiles] = createSignal<File[]>(props.request.files ?? [], { ownedWrite: true });
  const [label, setLabel] = createSignal("", { ownedWrite: true });
  const [customLabel, setCustomLabel] = createSignal("", { ownedWrite: true });
  const [tagText, setTagText] = createSignal("", { ownedWrite: true });
  const tags = () => parseTagInput(tagText());
  const tagsProblem = () => {
    const bad = tags().map(tagProblem).find(Boolean);
    return bad ?? (tags().length > maxTags ? `At most ${maxTags} tags` : undefined);
  };
  const [destination, setDestination] = createSignal("", { ownedWrite: true });
  const [fallback, setFallback] = createSignal("", { ownedWrite: true });
  const [edited, setEdited] = createSignal(false, { ownedWrite: true });
  const [start, setStart] = createSignal(true, { ownedWrite: true });
  const [skipCheck, setSkipCheck] = createSignal(false, { ownedWrite: true });
  const [over, setOver] = createSignal(false, { ownedWrite: true });
  const [busy, setBusy] = createSignal(false, { ownedWrite: true });
  const [results, setResults] = createSignal<Outcome[]>([], { ownedWrite: true });
  let picker: HTMLInputElement | undefined;
  let lastOptions: AddOptions = {};
  const sent = new Map<string, string | File>();

  const chosenLabel = () => (label() === newLabel ? customLabel().trim() : label());
  // The incomplete folder this add would go through, if any (E31.3).
  const [globalIncomplete, setGlobalIncomplete] = createSignal("", { ownedWrite: true });
  const incomplete = () => currentPrefs().labelIncomplete?.[chosenLabel()] || globalIncomplete();
  const labelPath = (name: string) => (name ? currentPrefs().labelPaths?.[name] : undefined);
  const suggested = () => labelPath(chosenLabel()) ?? fallback();

  onSettled(() => {
    onAddChange((change) => {
      if (change.mode) setMode(change.mode);
      if (change.uris) setText((t) => [t.trim(), change.uris].filter(Boolean).join("\n"));
      if (change.files?.length) {
        setFiles((list) => [...list, ...change.files!]);
        setMode("file");
      }
    });
    void api<Settings>("settings")
      .then((s) => setGlobalIncomplete(typeof s.values["rstorrent.incomplete_dir"] === "string" ? (s.values["rstorrent.incomplete_dir"] as string) : ""))
      .catch(() => undefined);
    void defaultDirectory().then((dir) => {
      setFallback(dir);
      if (!edited()) setDestination(labelPath(chosenLabel()) ?? dir);
    });
    return () => onAddChange(null);
  });

  const lines = createMemo(() =>
    text()
      .split("\n")
      .map((line, i) => ({ line: line.trim(), n: i + 1 }))
      .filter((l) => l.line !== ""),
  );
  const badLines = createMemo(() => lines().flatMap((l) => (lineProblem(l.line) ? [{ ...l, problem: lineProblem(l.line)! }] : [])));
  const goodLinks = () => lines().filter((l) => !lineProblem(l.line)).map((l) => l.line);
  const goodFiles = () => files().filter((f) => !fileProblem(f));
  const destinationProblem = () => (destination().trim() ? pathProblem(destination().trim()) : undefined);
  const ready = () => (goodLinks().length > 0 || goodFiles().length > 0) && !destinationProblem() && !busy() && actionsAvailable() && (label() !== newLabel || !!customLabel().trim()) && !tagsProblem();

  const chooseLabel = (value: string) => {
    setLabel(value);
    // Signal writes are batched: work from the value, not label().
    if (!edited()) setDestination(labelPath(value === newLabel ? customLabel().trim() : value) ?? fallback());
  };
  const addFiles = (list: FileList | null | undefined) => {
    if (!list?.length) return;
    setFiles((current) => [...current, ...Array.from(list)]);
  };

  const options = (): AddOptions => {
    const o: AddOptions = { start: start(), skipHashCheck: skipCheck() };
    // Only a folder the user chose is sent: otherwise the server picks the
    // label's folder or the default, through the incomplete folder (E31.3).
    const dir = destination().trim().replace(/(.)\/+$/, "$1");
    if (dir && edited()) o.directory = dir;
    if (chosenLabel()) o.label = chosenLabel();
    if (tags().length) o.tags = tags();
    return o;
  };

  const send = async (links: string[], torrents: File[], opts: AddOptions): Promise<AddResult> => {
    const total: AddResult = { accepted: [], failed: [] };
    const merge = (r: AddResult) => {
      total.accepted.push(...r.accepted);
      total.failed.push(...r.failed);
    };
    const jobs: Promise<void>[] = [];
    if (links.length) jobs.push(api<AddResult>("torrents", { method: "POST", body: { uris: links, options: opts } }).then(merge));
    if (torrents.length) {
      const form = new FormData();
      form.append("options", JSON.stringify(opts));
      for (const file of torrents) form.append("files", file, file.name);
      jobs.push(upload<AddResult>("torrents", form).then(merge));
    }
    await Promise.all(jobs);
    return total;
  };

  const submit = async () => {
    if (!ready()) return;
    setBusy(true);
    const links = goodLinks();
    const torrents = goodFiles();
    for (const link of links) sent.set(link, link);
    for (const file of torrents) sent.set(file.name, file);
    lastOptions = options();
    try {
      const result = await send(links, torrents, lastOptions);
      const done = new Set(result.accepted);
      // Close only when nothing is left to fix: lines or files that weren't valid stay.
      if (result.failed.length === 0 && badLines().length === 0 && files().every((f) => !fileProblem(f) || done.has(f.name))) {
        closeDialog();
        toast("info", result.accepted.length === 1 ? `Added ${result.accepted[0]}` : `Added ${count(result.accepted.length)} torrents`);
        return;
      }
      // Keep what didn't go in, so it can be fixed and sent again.
      setText(
        text()
          .split("\n")
          .filter((line) => !done.has(line.trim()))
          .join("\n"),
      );
      setFiles(files().filter((f) => !done.has(f.name)));
      setResults(outcomes(result));
    } catch (error) {
      toast("error", error instanceof ApiError ? error.message : "The server can't be reached.");
    } finally {
      setBusy(false);
    }
  };

  const mergeTrackers = async (source: string) => {
    const item = sent.get(source);
    if (item === undefined) return;
    try {
      const opts = { ...lastOptions, mergeTrackers: true };
      const result = await send(typeof item === "string" ? [item] : [], typeof item === "string" ? [] : [item], opts);
      const next = outcomes(result)[0];
      if (!next) return;
      // A duplicate answer either names the trackers it added or means there were none to add.
      const merged: Outcome =
        next.kind !== "duplicate" ? next : /new trackers?$/.test(next.text) ? { ...next, kind: "added" } : { ...next, kind: "error", text: `${next.text}; it has every tracker already` };
      setResults((list) => list.map((r) => (r.source === source ? merged : r)));
    } catch (error) {
      toast("error", error instanceof ApiError ? error.message : "The server can't be reached.");
    }
  };

  const labelOptions = () => [
    { value: "", label: "No label" },
    ...knownLabels().map((l) => ({ value: l, label: l })),
    { value: newLabel, label: "New label…" },
  ];

  return (
    <Modal
      title="Add torrent"
      width="add"
      onClose={closeDialog}
      footer={
        <>
          <Button onClick={closeDialog}>Cancel</Button>
          <Button variant="primary" disabled={!ready()} onClick={submit}>
            {busy() ? "Adding…" : "Add"}
          </Button>
        </>
      }
    >
      <SegmentedControl
        label="Add from"
        value={mode()}
        options={[
          { value: "magnet", label: "Magnet / URL" },
          { value: "file", label: ".torrent file" },
        ]}
        onChange={(v) => setMode(v as AddMode)}
      />
      <div class="add-source" hidden={mode() !== "magnet"}>
        <div class="field">
          <label class="field-label" for={textId}>
            Magnet links — one per line
          </label>
          <textarea
            id={textId}
            class={["add-links", { "add-links-invalid": badLines().length > 0 }]}
            value={text()}
            spellcheck={false}
            autofocus={mode() === "magnet"}
            placeholder={"magnet:?xt=urn:btih:…\nhttps://example.org/file.torrent"}
            aria-invalid={badLines().length ? "true" : undefined}
            aria-describedby={badLines().length ? `${textId}-bad` : undefined}
            onInput={(e) => setText(e.currentTarget.value)}
          />
          {badLines().length > 0 && (
            <ul id={`${textId}-bad`} class="add-bad">
              <For each={badLines()}>{(l) => <li>Line {l.n}: {l.problem}</li>}</For>
            </ul>
          )}
        </div>
      </div>
      <div class="add-source" hidden={mode() !== "file"}>
        <button
          type="button"
          class={["dropzone", { "dropzone-over": over() }]}
          onClick={() => picker?.click()}
          onDragOver={(e) => {
            if (!e.dataTransfer?.types.includes("Files")) return;
            e.preventDefault();
            e.stopPropagation();
            setOver(true);
          }}
          onDragLeave={() => setOver(false)}
          onDrop={(e) => {
            e.preventDefault();
            e.stopPropagation();
            setOver(false);
            addFiles(e.dataTransfer?.files);
          }}
        >
          <span class="dropzone-title">Drop .torrent files here</span>
          <span class="dropzone-hint">or click to browse</span>
        </button>
        <input
          ref={(el) => (picker = el)}
          class="visually-hidden"
          type="file"
          multiple
          accept=".torrent,application/x-bittorrent"
          tabindex={-1}
          aria-label="Choose .torrent files"
          onChange={(e) => {
            addFiles(e.currentTarget.files);
            e.currentTarget.value = "";
          }}
        />
        {files().length > 0 && (
          <ul class="add-files" aria-label="Chosen files">
            <For each={files()}>
              {(file) => (
                <li class={{ "add-file-bad": !!fileProblem(file) }}>
                  <span class="add-file-name">{file.name}</span>
                  <span class="add-file-size num">{fileProblem(file) ?? bytes(file.size)}</span>
                  <button type="button" class="add-file-remove" aria-label={`Remove ${file.name}`} onClick={() => setFiles(files().filter((f) => f !== file))}>
                    ×
                  </button>
                </li>
              )}
            </For>
          </ul>
        )}
      </div>
      <div class="add-grid">
        <PathField
          label="Destination"
          value={destination()}
          invalid={destinationProblem()}
          hint={
            !edited() && incomplete()
              ? `Downloads into ${incomplete()} first; rtorrent moves it here when it finishes.`
              : destination().trim()
                ? undefined
                : "rtorrent's default folder"
          }
          onInput={(v) => {
            setEdited(v !== suggested());
            setDestination(v);
          }}
        />
        <div class="add-label">
          <Select label="Label" value={label()} options={labelOptions()} onChange={chooseLabel} />
          {label() === newLabel && (
            <div class="input input-tall">
              <input
                type="text"
                aria-label="New label name"
                value={customLabel()}
                autofocus
                onInput={(e) => {
                  const name = e.currentTarget.value;
                  setCustomLabel(name);
                  if (!edited()) setDestination(labelPath(name.trim()) ?? fallback());
                }}
              />
            </div>
          )}
        </div>
      </div>
      <div class="field add-tags">
        <label class="field-label" for={`${textId}-tags`}>
          Tags (optional, comma-separated)
        </label>
        <div class={["input", "input-tall", { "input-invalid": !!tagsProblem() }]}>
          <input id={`${textId}-tags`} type="text" list={`${textId}-tag-list`} value={tagText()} autocomplete="off" placeholder="linux, iso" onInput={(e) => setTagText(e.currentTarget.value)} />
        </div>
        <datalist id={`${textId}-tag-list`}>
          <For each={knownTags()}>{(tag) => <option value={tag} />}</For>
        </datalist>
        {tagsProblem() && <span class="field-error">{tagsProblem()}</span>}
      </div>
      <div class="add-checks">
        <Checkbox label="Start immediately" checked={start()} onChange={(on) => setStart(on)} />
        <Checkbox label="Skip hash check" checked={skipCheck()} onChange={(on) => setSkipCheck(on)} />
        <Tooltip text="rtorrent has no sequential download mode">
          <Checkbox label="Sequential download" checked={false} disabled />
        </Tooltip>
      </div>
      {results().length > 0 && (
        <ul class="add-results" aria-label="Results" aria-live="polite">
          <For each={results()}>
            {(r) => (
              <li class={`add-result-${r.kind}`}>
                <span class="add-result-source" title={r.source}>
                  {r.source}
                </span>
                <span class="add-result-text">{r.kind === "duplicate" ? `${r.text} — merge trackers?` : r.text}</span>
                {r.kind === "duplicate" && (
                  <Button compact onClick={() => mergeTrackers(r.source)}>
                    Merge trackers
                  </Button>
                )}
              </li>
            )}
          </For>
        </ul>
      )}
    </Modal>
  );
}
