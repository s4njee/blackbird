import { useNavigate } from "@solidjs/router";
import { createEffect, createMemo, createSignal, For, onCleanup, onSettled, Show } from "solid-js";
import { Button } from "../../components/Button";
import { Input, Select } from "../../components/Field";
import { api, apiUrl } from "../../lib/api";
import { selection, view } from "../../lib/app";
import { A } from "../../lib/links";
import type { TorrentHistory, TrafficReport } from "../../lib/live/protocol";
import { bytes } from "../../lib/table/format";
import { StatusBar } from "../statusbar/StatusBar";
import "./stats.css";

type Period = TrafficReport["period"];
type Group = TrafficReport["group"];
const periods = [
  { value: "day", label: "Day" }, { value: "month", label: "Month" }, { value: "year", label: "Year" },
];
const groups = [
  { value: "total", label: "Daemon totals" }, { value: "label", label: "By label (estimated)" },
  { value: "tracker", label: "By tracker (estimated)" },
];
const kinds = [
  { value: "", label: "All events" }, { value: "added", label: "Added" },
  { value: "completed", label: "Completed" }, { value: "removed", label: "Removed" },
];
const periodFormat: Record<Period, string> = { day: "YYYY-MM-DD", month: "YYYY-MM", year: "YYYY" };
const pageSize = 100;
const names = (items: string[], blank: string, all: string) =>
  [{ value: "", label: all }, ...items.map((entry) => ({ value: `#${entry}`, label: entry || blank }))];

export function StatisticsNav(props: { page: "stats" | "traffic" | "torrent-history" }) {
  const links = [
    { id: "stats", name: "Live statistics" },
    { id: "traffic", name: "Traffic" },
    { id: "torrent-history", name: "Torrent History" },
  ];
  return <nav class="activity-nav" aria-label="Statistics views">
    <For each={links}>{(item) => <A href={`/${item.id}`} class="button" aria-current={item.id === props.page ? "page" : undefined}>{item.name}</A>}</For>
  </nav>;
}

function report<T>(endpoint: string, query: () => URLSearchParams) {
  const [data, setData] = createSignal<T | undefined>(undefined, { ownedWrite: true });
  const [error, setError] = createSignal("", { ownedWrite: true });
  const [busy, setBusy] = createSignal(false, { ownedWrite: true });
  let revision = 0;
  let delay: ReturnType<typeof setTimeout> | undefined;
  let interval: ReturnType<typeof setInterval> | undefined;
  const refresh = async () => {
    const id = ++revision;
    setBusy(true);
    try {
      const value = await api<T>(`${endpoint}?${query()}`);
      if (id === revision) { setData(() => value); setError(""); }
    } catch (e) {
      if (id === revision) setError(e instanceof Error ? e.message : "Could not load saved activity.");
    } finally {
      if (id === revision) setBusy(false);
    }
  };
  createEffect(query, () => {
    revision++;
    clearTimeout(delay);
    delay = setTimeout(() => void refresh(), 120);
  });
  onSettled(() => { interval = setInterval(() => { if (!busy()) void refresh(); }, 30_000); });
  onCleanup(() => { revision++; clearTimeout(delay); clearInterval(interval); });
  return { data, error, busy, refresh };
}

function Coverage(props: { data: { since?: string; updated?: string; retained: boolean; problem?: string } }) {
  return <>
    {props.data.problem && <p role="alert" class="stats-problem">{props.data.problem}</p>}
    <p class="activity-help">
      {props.data.since ? `Collecting since ${new Date(props.data.since).toLocaleString()}.` : "No samples saved yet."}
      {" "}{props.data.updated ? `Last observation ${new Date(props.data.updated).toLocaleString()}.` : "Collection starts when Blackbird is connected to rTorrent."}
    </p>
  </>;
}

export function TrafficPage() {
  const [period, setPeriod] = createSignal<Period>("day", { ownedWrite: true });
  const [group, setGroup] = createSignal<Group>("total", { ownedWrite: true });
  const [key, setKey] = createSignal("", { ownedWrite: true });
  const [from, setFrom] = createSignal("", { ownedWrite: true });
  const [to, setTo] = createSignal("", { ownedWrite: true });
  const [applied, setApplied] = createSignal({ from: "", to: "" }, { ownedWrite: true });
  const query = () => {
    const params = new URLSearchParams({ period: period(), group: group(), ...applied() });
    if (group() !== "total" && key() !== "") params.set("key", key().slice(1));
    return params;
  };
  const { data, error, busy, refresh } = report<TrafficReport>("traffic", query);
  const total = createMemo(() => data()?.rows.reduce((a, b) => ({ downloaded: a.downloaded + b.downloaded, uploaded: a.uploaded + b.uploaded }), { downloaded: 0, uploaded: 0 }));
  const table = (heading: string, rows: { name: string; downloaded: number; uploaded: number }[]) =>
    <table class="activity-table">
      <thead><tr><th scope="col">{heading}</th><th scope="col">Downloaded</th><th scope="col">Uploaded</th></tr></thead>
      <tbody><For each={rows}>{(row) => <tr><td>{row.name}</td><td class="num">{bytes(row.downloaded)}</td><td class="num">{bytes(row.uploaded)}</td></tr>}</For></tbody>
    </table>;
  return <div class="page">
    <div class="page-body stats-page"><div class="stats-dashboard">
      <StatisticsNav page="traffic" />
      <h1>Traffic</h1>
      <p class="activity-help">Persistent totals use UTC calendar periods. Only periods with measured traffic are listed. Gaps are not counted as zero.</p>
      <div class="activity-controls">
        <Select label="Period" value={period()} options={periods} onChange={(p) => {
          setPeriod(p as Period); setFrom(""); setTo(""); setApplied({ from: "", to: "" });
        }} />
        <Select label="Scope" value={group()} options={groups} onChange={(g) => { setGroup(g as Group); setKey(""); }} />
        <Show when={group() !== "total"}>
          <Select label={group() === "tracker" ? "Tracker" : "Label"} value={key()}
            options={[{ value: "", label: group() === "tracker" ? "All trackers" : "All labels" }, ...(data()?.group === group() ? data()!.groups.map((g) => ({ value: `#${g.key}`, label: g.name })) : [])]} onChange={setKey} />
        </Show>
        <Input label="From (UTC)" value={from()} placeholder={periodFormat[period()]} onInput={setFrom} />
        <Input label="Through (UTC)" value={to()} placeholder={periodFormat[period()]} onInput={setTo} />
        <Button onClick={() => setApplied({ from: from().trim(), to: to().trim() })}>Apply dates</Button>
      </div>
      <div class="activity-controls">
        <Button onClick={() => void refresh()} disabled={busy()}>Refresh</Button>
        <a class="button" download="blackbird-traffic.csv" href={apiUrl(`traffic?${query()}&export=csv`)}>Export CSV</a>
      </div>
      {group() !== "total" && <p class="activity-help">These are estimates from torrent counters. Each torrent is assigned to its first tracker host or Unknown. The daemon totals are measured independently.</p>}
      {error() && <p class="stats-problem" role="alert">{error()}</p>}
      <Show when={data()} fallback={!error() && <p role="status">Loading traffic…</p>}>
        {(report) => <>
          <Coverage data={report()} />
          <Show when={report().rows.length} fallback={<p>No measured traffic matches these filters.</p>}>
            <p class="activity-help">Total for these periods · {bytes(total()?.downloaded ?? 0)} downloaded · {bytes(total()?.uploaded ?? 0)} uploaded</p>
            {table("Period (UTC)", report().rows.map((r) => ({ ...r, name: r.period })))}
          </Show>
          <Show when={report().groups.length && group() !== "total"}>
            <h2>{group() === "tracker" ? "Tracker estimates" : "Label estimates"}</h2>
            {table(group() === "tracker" ? "Tracker" : "Label", report().groups)}
          </Show>
        </>}
      </Show>
    </div></div>
    <StatusBar />
  </div>;
}

export function TorrentHistoryPage() {
  const nav = useNavigate();
  const [kind, setKind] = createSignal("", { ownedWrite: true });
  const [label, setLabel] = createSignal("", { ownedWrite: true });
  const [tracker, setTracker] = createSignal("", { ownedWrite: true });
  const [search, setSearch] = createSignal("", { ownedWrite: true });
  const [offset, setOffset] = createSignal(0, { ownedWrite: true });
  const query = () => {
    const params = new URLSearchParams({ kind: kind(), q: search(), offset: String(offset()), limit: String(pageSize) });
    if (label() !== "") params.set("label", label().slice(1));
    if (tracker() !== "") params.set("tracker", tracker().slice(1));
    return params;
  };
  const { data, error, busy, refresh } = report<TorrentHistory>("torrent-history", query);
  const openTorrent = (hash: string) => {
    view.setFilter({ search: `hash:${hash}` });
    selection.click(hash);
    nav("/");
  };
  return <div class="page">
    <div class="page-body stats-page"><div class="stats-dashboard">
      <StatisticsNav page="torrent-history" />
      <h1>Torrent History</h1>
      <p class="activity-help">Observed adds, completions, and removals, including torrents no longer in the library. Labels and trackers are kept as they were when observed.</p>
      <div class="activity-controls">
        <Input label="Search history" value={search()} placeholder="Torrent name or hash" onInput={(value) => { setOffset(0); setSearch(value); }} />
        <Select label="Event" value={kind()} options={kinds} onChange={(value) => { setOffset(0); setKind(value); }} />
        <Select label="Label" value={label()} options={names(data()?.labels ?? [], "Unlabeled", "All labels")} onChange={(value) => { setOffset(0); setLabel(value); }} />
        <Select label="Tracker" value={tracker()} options={names(data()?.trackers ?? [], "Unknown", "All trackers")} onChange={(value) => { setOffset(0); setTracker(value); }} />
      </div>
      <div class="activity-controls">
        <Button onClick={() => void refresh()} disabled={busy()}>Refresh</Button>
        <a class="button" download="blackbird-torrent-history.csv" href={apiUrl(`torrent-history?${query()}&export=csv`)}>Export CSV</a>
      </div>
      {error() && <p class="stats-problem" role="alert">{error()}</p>}
      <Show when={data()} fallback={!error() && <p role="status">Loading history…</p>}>
        {(report) => <>
          <Coverage data={report()} />
          <Show when={report().entries.length} fallback={<p>No events match these filters.</p>}>
            <div class="activity-scroll">
              <table class="activity-table">
                <thead><tr><th scope="col">Observed</th><th scope="col">Event</th><th scope="col">Torrent</th><th scope="col">Label</th><th scope="col">Tracker</th></tr></thead>
                <tbody><For each={report().entries}>{(entry) => <tr>
                  <td><time datetime={entry.at}>{new Date(entry.at).toLocaleString()}</time></td>
                  <td>{kinds.find((item) => item.value === entry.kind)?.label}</td>
                  <td>{entry.name || entry.hash}{entry.live && <Button compact onClick={() => openTorrent(entry.hash)}>Open torrent</Button>}</td>
                  <td>{entry.label || "Unlabeled"}</td><td>{entry.tracker || "Unknown"}</td>
                </tr>}</For></tbody>
              </table>
            </div>
          </Show>
          <div class="activity-controls">
            <Button disabled={offset() === 0} onClick={() => setOffset(Math.max(0, offset() - pageSize))}>Previous page</Button>
            <Button disabled={offset() + pageSize >= report().total} onClick={() => setOffset(offset() + pageSize)}>Next page</Button>
            <span>{report().total} matching events</span>
          </div>
        </>}
      </Show>
    </div></div>
    <StatusBar />
  </div>;
}
