import { createSignal, For, onSettled } from "solid-js";
import { Button } from "../../../components/Button";
import { toast } from "../../../components/Toast";
import { api } from "../../../lib/api";
import { live } from "../../../lib/app";
import type { RCSnippet, Settings } from "../../../lib/live/protocol";

export function Advanced(props: { settings?: Settings }) {
  const [rc, setRC] = createSignal("", { ownedWrite: true });
  const [error, setError] = createSignal("", { ownedWrite: true });
  const overrides = () => Object.entries(props.settings?.polling?.overrides ?? {});
  const settings = () => props.settings;
  const load = () => {
    setError("");
    void api<RCSnippet>("settings/rc-snippet").then((result) => setRC(result.text)).catch((failure: unknown) => {
      setError(failure instanceof Error ? failure.message : "The configuration could not be generated.");
    });
  };
  onSettled(load);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(rc());
      toast("info", "Copied .rtorrent.rc");
    } catch {
      setError("The browser could not copy the configuration.");
    }
  };
  return (
    <>
      <dl class="settings-facts">
        <dt>Web server</dt><dd>{live.hello()?.serverVersion ?? "—"}</dd>
        <dt>rtorrent</dt><dd>{live.hello()?.daemon?.version ?? "—"}</dd>
        <dt>libtorrent</dt><dd>{live.hello()?.daemon?.libtorrent ?? "—"}</dd>
        <dt>RPC protocol</dt><dd>{live.hello()?.daemon?.rpc.toUpperCase() ?? "—"}</dd>
      </dl>
      <section class="settings-subsection" aria-labelledby="polling-settings">
        <h3 id="polling-settings">Polling overrides</h3>
        {overrides().length ? (
          <dl class="settings-facts">
            <For each={overrides()} keyed={(item) => item[0]}>
              {(item) => <><dt><code>polling.{item()[0]}</code></dt><dd>{item()[1]}</dd></>}
            </For>
          </dl>
        ) : <p>No overrides configured.</p>}
        {settings()?.polling && <p class="settings-hint">
          Active {settings()!.polling!.activeMs} ms · Full {settings()!.polling!.fullMs} ms · Backoff {settings()!.polling!.backoff}
        </p>}
      </section>
      <section class="settings-subsection" aria-labelledby="rc-snippet">
        <div class="settings-section-title"><h3 id="rc-snippet">.rtorrent.rc</h3><Button disabled={!rc()} onClick={() => void copy()}>Copy configuration</Button></div>
        {error() && <p role="alert" class="settings-failure">{error()}</p>}
        {rc() ? <pre tabindex="0" aria-label="Generated rtorrent configuration">{rc()}</pre> :
          error() ? <Button onClick={load}>Retry configuration</Button> : <p role="status">Generating configuration…</p>}
      </section>
      <section class="settings-subsection" aria-labelledby="settings-catalogue">
        <h3 id="settings-catalogue">Current values</h3>
        <dl class="settings-facts">
          <For each={settings()?.catalogue ?? []} keyed={(key) => key.id}>
            {(key) => <><dt><code>{key().id}</code></dt><dd>{String(settings()?.values[key().id] ?? "Unavailable")}</dd></>}
          </For>
        </dl>
      </section>
    </>
  );
}
