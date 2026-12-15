import { useNavigate } from "@solidjs/router";
import { createEffect, createSignal, For, onCleanup, onSettled, Show } from "solid-js";
import { Button } from "../../../components/Button";
import { Checkbox, Input, Select } from "../../../components/Field";
import { api, ApiError, apiUrl } from "../../../lib/api";
import { live, selection, view } from "../../../lib/app";
import { href } from "../../../lib/links";
import type { DiagnosticCheck, DiagnosticReport, PortStatus, SystemLog } from "../../../lib/live/protocol";

const sources = [
  { value: "", label: "All sources" },
  { value: "blackbird", label: "Blackbird" },
  { value: "automation", label: "Automation" },
  { value: "audit", label: "Audit" },
  { value: "rtorrent-rpc", label: "rTorrent RPC" },
  { value: "rtorrent", label: "Managed rTorrent log" },
];
const levels = [
  { value: "", label: "All levels" },
  { value: "info", label: "Info" },
  { value: "warn", label: "Warning" },
  { value: "error", label: "Error" },
];
const ranges = [
  { value: "1", label: "Last hour" },
  { value: "24", label: "Last 24 hours" },
  { value: "168", label: "Last 7 days" },
  { value: "", label: "All retained" },
];

function describe(error: unknown) {
  return error instanceof ApiError ? error.message : "Could not reach Blackbird.";
}

export function SystemLogPanel() {
  const nav = useNavigate();
  const [log, setLog] = createSignal<SystemLog | undefined>(undefined, { ownedWrite: true });
  const [source, setSource] = createSignal("", { ownedWrite: true });
  const [level, setLevel] = createSignal("", { ownedWrite: true });
  const [hours, setHours] = createSignal("24", { ownedWrite: true });
  const [q, setQ] = createSignal("", { ownedWrite: true });
  const [follow, setFollow] = createSignal(true, { ownedWrite: true });
  const [problem, setProblem] = createSignal("", { ownedWrite: true });
  let timer: ReturnType<typeof setInterval> | undefined;
  let filterTimer: ReturnType<typeof setTimeout> | undefined;
  let request = 0;
  const query = () => new URLSearchParams({ source: source(), level: level(), hours: hours(), q: q().trim(), limit: "500" });
  const refresh = async () => {
    const id = ++request;
    try {
      const result = await api<SystemLog>(`system-log?${query()}`);
      if (id === request) { setLog(result); setProblem(""); }
    } catch (e) {
      if (id === request) setProblem(describe(e));
    }
  };
  createEffect(query, () => {
    clearTimeout(filterTimer);
    filterTimer = setTimeout(() => { void refresh(); }, 150);
  });
  onSettled(() => {
    timer = setInterval(() => { if (follow()) void refresh(); }, 3_000);
  });
  onCleanup(() => { clearInterval(timer); clearTimeout(filterTimer); request++; });
  const openTorrent = (hash: string) => {
    view.setFilter({ search: `hash:${hash}` });
    selection.click(hash);
    nav("/");
  };
  return <section class="settings-subsection support">
    <p class="settings-hint">Connection, automation, audit, and daemon events. Filters only change this view. Shared exports omit messages, torrent IDs, job IDs, and other personal details.</p>
    <div class="support-controls">
      <Input label="Search log" value={q()} onInput={setQ} placeholder="Message, torrent hash, or job ID" />
      <Select label="Source" value={source()} options={sources} onChange={setSource} />
      <Select label="Severity" value={level()} options={levels} onChange={setLevel} />
      <Select label="Time range" value={hours()} options={ranges} onChange={setHours} />
    </div>
    <div class="settings-inline-actions">
      <Checkbox label="Follow new entries" checked={follow()} onChange={setFollow} />
      <Button onClick={() => void refresh()}>Refresh</Button>
      <a class="button" href={apiUrl(`system-log?${query()}&export=1`)} download="blackbird-system-log.txt">Download redacted log</a>
    </div>
    <Show when={problem()}><p role="alert" class="settings-failure">{problem()}</p></Show>
    <Show when={log()} fallback={!problem() && <p role="status">Loading system log…</p>}>
      {(data) => <>
        <p class="settings-hint">{data().hostLog}</p>
        {!data().retained && <p role="status">The journal could not be saved to disk. New entries may be lost on restart.</p>}
        <Show when={data().entries.length} fallback={<p>No entries match these filters.</p>}>
          <div class="support-table">
            <table aria-label="System log entries">
              <thead><tr><th scope="col">Time</th><th scope="col">Source</th><th scope="col">Severity</th><th scope="col">Message</th></tr></thead>
              <tbody>
                <For each={data().entries}>
                  {(entry) => <tr>
                    <td><time datetime={entry.at}>{new Date(entry.at).toLocaleString()}</time>{entry.approximateTime && <span title="This line had no timestamp. Showing the host log file’s modification time."> ≈</span>}</td>
                    <td>{sources.find((item) => item.value === entry.source)?.label ?? entry.source}</td>
                    <td><span data-status={entry.level === "error" ? "failure" : entry.level === "warn" ? "warning" : "unavailable"}>{levels.find((item) => item.value === entry.level)?.label}</span></td>
                    <td>{entry.message}
                      <Show when={entry.hash && live.store.slotOf(entry.hash) !== undefined && entry.hash}>
                        {(hash) => <Button compact onClick={() => openTorrent(hash())}>Open torrent</Button>}
                      </Show>
                      {entry.jobId && <a class="support-link" href={href(`/settings/autoextract#${encodeURIComponent(entry.jobId)}`)}>AutoExtract jobs</a>}
                    </td>
                  </tr>}
                </For>
              </tbody>
            </table>
          </div>
        </Show>
      </>}
    </Show>
  </section>;
}

const statusWords: Record<DiagnosticCheck["status"], string> = { pass: "Pass", warning: "Warning", failure: "Failure", unavailable: "Unavailable" };

export function DiagnosticsPanel() {
  const [report, setReport] = createSignal<DiagnosticReport | undefined>(undefined, { ownedWrite: true });
  const [busy, setBusy] = createSignal(false, { ownedWrite: true });
  const [portBusy, setPortBusy] = createSignal(false, { ownedWrite: true });
  const [port, setPort] = createSignal("", { ownedWrite: true });
  const [message, setMessage] = createSignal("", { ownedWrite: true });
  const [error, setError] = createSignal("", { ownedWrite: true });
  const refresh = async () => {
    setBusy(true); setError("");
    try { setReport(await api<DiagnosticReport>("diagnostics")); }
    catch (e) { setError(describe(e)); }
    finally { setBusy(false); }
  };
  onSettled(() => { void refresh(); });
  const checkPort = async () => {
    setPortBusy(true); setPort("");
    try { setPort((await api<PortStatus>("diagnostics/port", { method: "POST" })).how); }
    catch (e) { setPort(describe(e)); }
    finally { setPortBusy(false); }
  };
  const copy = async () => {
    const value = report()?.redacted;
    if (!value) return;
    try { await navigator.clipboard.writeText(value); setMessage("Redacted report copied."); }
    catch { setMessage("Clipboard unavailable. Select the report text to copy it."); }
  };
  return <section class="settings-subsection support">
    <p class="settings-hint">Read-only checks on the Blackbird server. They do not test writes, install daemon hooks, or run an external port check.</p>
    <div class="settings-inline-actions">
      <Button disabled={busy()} onClick={() => void refresh()}>{busy() ? "Checking…" : "Run checks again"}</Button>
      <Show when={report()?.externalPortCheck}>
        <Button disabled={portBusy()} onClick={() => void checkPort()}>{portBusy() ? "Testing port…" : "Run external port check"}</Button>
      </Show>
    </div>
    {port() && <p role="status">{port()}</p>}
    {error() && <p role="alert" class="settings-failure">{error()}</p>}
    <Show when={report()}>
      {(data) => <>
        <p class="settings-hint">Checked {new Date(data().at).toLocaleString()}. For a single torrent, use its Why? tab.</p>
        <For each={[...new Set(data().checks.map((item) => item.group))]}>
          {(group) => <section class="support-group">
            <h3>{group}</h3>
            <For each={data().checks.filter((item) => item.group === group)}>
              {(item) => <div class="support-check">
                <h4>{item.label}</h4><span data-status={item.status}>{statusWords[item.status]}</span>
                <p>{item.evidence}</p><p class="settings-hint">{item.next}</p>
              </div>}
            </For>
          </section>}
        </For>
        <details class="support-report">
          <summary>Preview redacted report</summary>
          <p class="settings-hint">The shareable report excludes paths, endpoints, account details, and raw errors.</p>
          <pre>{data().redacted}</pre>
          <Button onClick={() => void copy()}>Copy redacted report</Button>
          {message() && <p role="status">{message()}</p>}
        </details>
      </>}
    </Show>
  </section>;
}
