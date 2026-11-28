import { createSignal, onSettled } from "solid-js";
import { api } from "../../lib/api";
import { defaultDirectory, pressure, volumeFor } from "../../lib/disk";
import type { Stats, Volume } from "../../lib/live/protocol";
import { bytes } from "../../lib/table/format";

/** What the footer shows for a volume, or null to hide it (size unknown). */
export function footerFor(volume: Volume | null): { path: string; text: string; used: number; tone: string } | null {
  if (!volume || volume.total === null || volume.free === null || volume.total <= 0) return null;
  const used = Math.max(0, Math.min(1, (volume.total - volume.free) / volume.total));
  return { path: volume.name || volume.path, text: `${bytes(volume.total - volume.free)} / ${bytes(volume.total)}`, used, tone: pressure(used) };
}

const refresh = 60_000;

/** Sidebar footer (frame 1a): the default download volume's space. */
export function DiskFooter() {
  const [volume, setVolume] = createSignal<Volume | null>(null, { ownedWrite: true });
  onSettled(() => {
    let stopped = false;
    const load = async () => {
      try {
        const [stats, directory] = await Promise.all([api<Stats>("stats"), defaultDirectory()]);
        if (!stopped) setVolume(volumeFor(stats.volumes, directory));
      } catch {
        if (!stopped) setVolume(null);
      }
    };
    void load();
    const timer = setInterval(load, refresh);
    return () => {
      stopped = true;
      clearInterval(timer);
    };
  });
  const shown = () => footerFor(volume());
  return (
    <>
      {shown() && (
        <div class="disk-footer" title={volume()?.path}>
          <div class="disk-row num">
            <span class="disk-path">{shown()!.path}</span>
            <span>{shown()!.text}</span>
          </div>
          <div class="disk-track" role="meter" aria-label={`${shown()!.path} used`} aria-valuemin="0" aria-valuemax="100" aria-valuenow={Math.round(shown()!.used * 100)}>
            <span class={["disk-fill", `disk-${shown()!.tone}`]} style={{ "--fill": String(shown()!.used) }} />
          </div>
        </div>
      )}
    </>
  );
}
