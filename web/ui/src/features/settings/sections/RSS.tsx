import { createSignal, For, onCleanup, onSettled, Show } from "solid-js";
import { Button } from "../../../components/Button";
import { Checkbox, Input, Select } from "../../../components/Field";
import { api, ApiError } from "../../../lib/api";
import type { RSSFeed, RSSPreview, RSSPreviewItem, RSSRule, RSSView } from "../../../lib/live/protocol";
import { parseTagInput } from "../../../lib/tags";

type Rule = Omit<RSSRule, "tags"> & { key: number; tags: string };
type Feed = Omit<RSSFeed, "rules" | "intervalMinutes"> & { key: number; rules: Rule[]; interval: string };
let serial = 0;
const newRule = (rule?: RSSRule): Rule => ({
  key: serial++, name: rule?.name ?? "", enabled: rule?.enabled ?? true,
  match: rule?.match ?? "words", include: rule?.include ?? "", exclude: rule?.exclude ?? "",
  destination: rule?.destination ?? "", label: rule?.label ?? "", start: rule?.start ?? true,
  tags: (rule?.tags ?? []).join(", "),
});
const newFeed = (feed?: RSSFeed): Feed => ({
  key: serial++, id: feed?.id, name: feed?.name ?? "", url: feed?.url ?? "", enabled: feed?.enabled ?? false,
  interval: String(feed?.intervalMinutes ?? 15), includeExisting: feed?.includeExisting ?? false,
  rules: feed?.rules.map(newRule) ?? [],
});
const wire = (feed: Feed): RSSFeed => ({
  id: feed.id, name: feed.name, url: feed.url, enabled: feed.enabled,
  includeExisting: feed.includeExisting, intervalMinutes: Number(feed.interval),
  rules: feed.rules.map((rule) => ({
    name: rule.name, enabled: rule.enabled, match: rule.match, include: rule.include,
    exclude: rule.exclude, destination: rule.destination, label: rule.label, start: rule.start,
    tags: parseTagInput(rule.tags),
  })),
});
const errorText = (error: unknown, fallback: string) => error instanceof ApiError ? error.message : fallback;
const modes = [{ value: "words", label: "Words in title" }, { value: "regex", label: "Regular expression" }];

export function RSSPanel() {
  const [feeds, setFeeds] = createSignal<Feed[]>([], { ownedWrite: true });
  const [data, setData] = createSignal<RSSView | undefined>(undefined, { ownedWrite: true });
  const [selected, select] = createSignal<number | undefined>(undefined, { ownedWrite: true });
  const [dirty, setDirty] = createSignal(false, { ownedWrite: true });
  const [busy, setBusy] = createSignal(false, { ownedWrite: true });
  const [checking, setChecking] = createSignal(false, { ownedWrite: true });
  const [notice, setNotice] = createSignal("", { ownedWrite: true });
  const [error, setError] = createSignal("", { ownedWrite: true });
  const [preview, setPreview] = createSignal<RSSPreviewItem[] | undefined>(undefined, { ownedWrite: true });
  const selectedFeed = () => feeds().find((f) => f.key === selected());
  let timer: ReturnType<typeof setInterval> | undefined;
  let query = 0;
  const load = async (first = false) => {
    try {
      const state = await api<RSSView>("rss");
      setData(state);
      if (first) {
        const drafts = state.feeds.map(newFeed);
        setFeeds(drafts); select(drafts[0]?.key);
        setError("");
      }
    } catch (err) {
      if (first) setError(errorText(err, "RSS subscriptions could not be loaded."));
    }
  };
  onSettled(() => {
    void load(true);
    timer = setInterval(() => { void load(); }, 10_000);
  });
  onCleanup(() => { clearInterval(timer); query++; });

  const changed = () => { setDirty(true); setNotice(""); setPreview(undefined); setError(""); query++; setChecking(false); };
  const edit = (key: number, change: Partial<Feed>) => {
    setFeeds((old) => old.map((f) => f.key === key ? { ...f, ...change } : f));
    changed();
  };
  const editRule = (feed: Feed, id: number, change: Partial<Rule>) =>
    edit(feed.key, { rules: feed.rules.map((r) => r.key === id ? { ...r, ...change } : r) });
  const move = (feed: Feed, from: number, step: number) => {
    const to = from + step;
    if (to < 0 || to >= feed.rules.length) return;
    const list = [...feed.rules];
    [list[from], list[to]] = [list[to], list[from]];
    edit(feed.key, { rules: list });
  };
  const save = async () => {
    setBusy(true); setError(""); setNotice("");
    const current = feeds().findIndex((f) => f.key === selected());
    try {
      const state = await api<RSSView>("rss", { method: "PUT", body: { feeds: feeds().map(wire) } });
      const drafts = state.feeds.map(newFeed);
      setData(state); setFeeds(drafts); select((drafts[current] ?? drafts[0])?.key);
      setDirty(false); setNotice("RSS subscriptions saved.");
    } catch (err) { setError(errorText(err, "RSS subscriptions could not be saved.")); }
    finally { setBusy(false); }
  };
  const test = async (feed: Feed) => {
    const id = ++query;
    setPreview(undefined); setChecking(true); setError(""); setNotice("");
    try {
      const result = await api<RSSPreview>("rss/preview", { method: "POST", body: wire(feed) });
      if (id === query) setPreview(result.items);
    } catch (err) {
      if (id === query) setError(errorText(err, "The feed could not be previewed."));
    } finally { if (id === query) setChecking(false); }
  };
  const check = async (feed: Feed) => {
    setError(""); setNotice("");
    try {
      await api(`rss/${feed.id}/check`, { method: "POST" });
      setNotice("Check scheduled with the saved rules.");
      void load();
    } catch (err) { setError(errorText(err, "The check could not be scheduled.")); }
  };
  return <section class="settings-subsection rss-panel">
    <p class="settings-hint">Subscribe to RSS or Atom torrent feeds and use ordered rules to download matching titles. The first enabled rule that matches wins. A preview never downloads torrents.</p>
    <Show when={data()} fallback={!error() && <p role="status">Loading RSS subscriptions…</p>}>
      <fieldset disabled={busy()}>
        <div class="rss-controls">
          <Select label="Subscription" value={selected() === undefined ? "" : String(selected())}
            options={feeds().length ? feeds().map((f, i) => ({ value: String(f.key), label: f.name || `New feed ${i + 1}` })) : [{ value: "", label: "No subscriptions yet" }]}
            onChange={(value) => { query++; setChecking(false); setPreview(undefined); select(Number(value)); setError(""); }} />
          <Button onClick={() => { const feed = newFeed(); setFeeds((old) => [...old, feed]); select(feed.key); changed(); }}>Add subscription</Button>
        </div>
        <Show when={selectedFeed()}>
          {(feed) => <div class="rss-editor">
            <Input label="Feed name" value={feed().name} onInput={(name) => edit(feed().key, { name })} />
            <Input label="Feed URL" value={feed().url} placeholder="https://example.com/torrents.rss" onInput={(url) => edit(feed().key, { url })} />
            <Input label="Check interval (minutes)" type="number" value={feed().interval} onInput={(interval) => edit(feed().key, { interval })} />
            <Checkbox label="Enable automatic downloads" checked={feed().enabled} onChange={(enabled) => edit(feed().key, { enabled })} />
            <Checkbox label="Download existing matches on the first check" checked={feed().includeExisting} onChange={(includeExisting) => edit(feed().key, { includeExisting })} />
            <p class="settings-hint">By default, the first check remembers the current entries without downloading them. Editing the feed URL starts a new baseline.</p>

            <h3>Download rules</h3>
            <p class="settings-hint">Words mode requires all include words and rejects any exclude word. Matching ignores case. Use the arrows to change priority.</p>
            <For each={feed().rules} keyed={(r) => r.key}>
              {(rule, i) => <fieldset class="watch-folder">
                <legend>Rule {i() + 1}</legend>
                <div class="rss-controls">
                  <Button compact disabled={i() === 0} onClick={() => move(feed(), i(), -1)}>Move rule up</Button>
                  <Button compact disabled={i() + 1 === feed().rules.length} onClick={() => move(feed(), i(), 1)}>Move rule down</Button>
                  <Button compact variant="danger" onClick={() => edit(feed().key, { rules: feed().rules.filter((r) => r.key !== rule().key) })}>Remove rule</Button>
                </div>
                <Input label="Rule name" value={rule().name} onInput={(name) => editRule(feed(), rule().key, { name })} />
                <Select label="Match mode" value={rule().match} options={modes} onChange={(match) => editRule(feed(), rule().key, { match: match as RSSRule["match"] })} />
                <Input label="Include" value={rule().include} onInput={(include) => editRule(feed(), rule().key, { include })} />
                <Input label="Exclude" value={rule().exclude} onInput={(exclude) => editRule(feed(), rule().key, { exclude })} />
                <Input label="Destination" value={rule().destination} placeholder="Daemon default" onInput={(destination) => editRule(feed(), rule().key, { destination })} />
                <Input label="Label" value={rule().label} onInput={(label) => editRule(feed(), rule().key, { label })} />
                <Input label="Tags" value={rule().tags} placeholder="Comma-separated" onInput={(tags) => editRule(feed(), rule().key, { tags })} />
                <Checkbox label="Enable this rule" checked={rule().enabled} onChange={(enabled) => editRule(feed(), rule().key, { enabled })} />
                <Checkbox label="Start matching torrents" checked={rule().start} onChange={(start) => editRule(feed(), rule().key, { start })} />
              </fieldset>}
            </For>
            <div class="rss-controls">
              <Button onClick={() => edit(feed().key, { rules: [...feed().rules, newRule()] })}>Add rule</Button>
              <Button disabled={checking()} onClick={() => void test(feed())}>{checking() ? "Fetching preview…" : "Preview matches"}</Button>
              <Button disabled={dirty() || !feed().id || !feed().enabled} onClick={() => void check(feed())}>Check saved feed now</Button>
              <Button variant="danger" onClick={() => {
                const drafts = feeds().filter((f) => f.key !== feed().key);
                setFeeds(drafts); select(drafts[0]?.key); changed();
              }}>Remove subscription</Button>
            </div>
            <Show when={data()?.statuses.find((s) => s.feedId === feed().id)}>
              {(status) => <p class="settings-hint">
                {status().checked ? `Last checked ${new Date(status().checked!).toLocaleString()}.` : "Not checked yet."}
                {status().error ? ` ${status().error}` : feed().enabled && !status().initialized ? " Waiting for the first check." : ""}
              </p>}
            </Show>
          </div>}
        </Show>
        <Button variant="primary" disabled={!dirty()} onClick={() => void save()}>Save RSS subscriptions</Button>
      </fieldset>
    </Show>
    {notice() && <p role="status">{notice()}</p>}
    {error() && <p role="alert" class="settings-failure">{error()}</p>}
    <Show when={preview()}>
      {(items) => <div>
        <h3>Feed preview</h3>
        <p class="settings-hint">Shows which rule would match each title, not whether it has already been processed.</p>
        <Show when={items().length} fallback={<p>No readable entries in this feed.</p>}>
          <ul><For each={items()}>{(item) => <li>{item.title} · {item.rule ? `Matches ${item.rule}` : "No match"}{!item.download ? " · No download link" : ""}</li>}</For></ul>
        </Show>
      </div>}
    </Show>
    <Show when={selectedFeed()?.id}>
      {(id) => <div>
        <h3>Recent download activity</h3>
        <Show when={data()?.history.some((item) => item.feedId === id())} fallback={<p class="settings-hint">No matching items have been processed.</p>}>
          <ul><For each={data()?.history.filter((item) => item.feedId === id())}>
            {(item) => <li><time datetime={item.at}>{new Date(item.at).toLocaleString()}</time> · {item.status} · {item.title} · {item.message}</li>}
          </For></ul>
        </Show>
      </div>}
    </Show>
  </section>;
}
