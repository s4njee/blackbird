import { For } from "solid-js";
import { live } from "../../../lib/app";
import { WatchFolders } from "./WatchFolders";

export function Directories() {
  const roots = () => live.hello()?.roots ?? [];
  return (
    <>
    <section class="settings-subsection" aria-labelledby="download-roots">
      <h3 id="download-roots">Download roots</h3>
      {roots().length ? (
        <ul><For each={roots()}>{(root) => <li><code>{root}</code></li>}</For></ul>
      ) : <p>No download roots configured.</p>}
      <p class="settings-hint">Set download roots in config.toml.</p>
    </section>
    <WatchFolders />
    </>
  );
}
