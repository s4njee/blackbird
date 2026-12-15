import { createMemo, onSettled, Show } from "solid-js";
import { A } from "../../lib/links";
import { diskSpace, diskSpaceAmount, refreshDiskSpace } from "../../lib/diskSpace";

export function DiskSpaceBanner() {
  const warnings = createMemo(() => diskSpace()?.volumes.filter((v) => v.status === "low") ?? []);
  onSettled(() => {
    const cancel = new AbortController();
    const refresh = () => { void refreshDiskSpace(cancel.signal).catch(() => undefined); };
    refresh();
    const timer = setInterval(refresh, 10_000);
    return () => { clearInterval(timer); cancel.abort(); };
  });
  return <Show when={warnings().length > 0}>
    <div class="banner disk-space-banner" role="status">
      <span><strong>Low disk space</strong> · {warnings()[0].paths[0]} · {diskSpaceAmount(warnings()[0])}
        {warnings().length > 1 ? ` · ${warnings().length - 1} more ${warnings().length === 2 ? "filesystem" : "filesystems"}` : ""}</span>
      <A href="/settings/disk-space">View storage</A>
    </div>
  </Show>;
}
