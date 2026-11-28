import { pressure } from "../../lib/disk";
import type { GlobalData, LabelUsage, Stats, Volume } from "../../lib/live/protocol";
import { bytes, count, rate, ratio } from "../../lib/table/format";

export type TorrentTotals = { all: number; downloading: number; seeding: number; stopped: number; errored: number };

export function statCards(global: GlobalData | null, torrents: TorrentTotals, stats: Stats | undefined) {
  const volumes = stats?.volumes.filter((volume): volume is KnownVolume => knownVolume(volume)) ?? [];
  const total = volumes.reduce((sum, volume) => sum + volume.total, 0);
  const free = volumes.reduce((sum, volume) => sum + Math.min(volume.total, volume.free), 0);
  const down = global?.downloaded ?? stats?.downloaded ?? 0;
  const up = global?.uploaded ?? stats?.uploaded ?? 0;
  return [
    { label: "Download", value: global ? rate(global.down) : "—", detail: `${count(torrents.downloading)} active`, tone: "download" },
    { label: "Upload", value: global ? rate(global.up) : "—", detail: `${count(torrents.seeding)} seeding`, tone: "upload" },
    { label: "Session ratio", value: down ? ratio(up / down) : "—", detail: `${bytes(up)} up / ${bytes(down)} down` },
    { label: "Torrents", value: count(torrents.all), detail: `${count(torrents.stopped)} stopped · ${count(torrents.errored)} errored` },
    { label: "Disk free", value: total ? bytes(free) : "—", detail: total ? `of ${bytes(total)} across ${count(volumes.length)} ${volumes.length === 1 ? "volume" : "volumes"}` : "No usage reported" },
  ];
}

type KnownVolume = Volume & { total: number; free: number };

export function knownVolume(volume: Volume): volume is KnownVolume {
  return volume.total !== null && volume.total > 0 && volume.free !== null;
}

export function volumeUsage(volume: Volume) {
  if (!knownVolume(volume)) return null;
  const free = Math.max(0, Math.min(volume.free, volume.total));
  const used = volume.total - free;
  const fraction = used / volume.total;
  return { used, total: volume.total, free, fraction, tone: pressure(fraction) };
}

export function labelUsage(labels: readonly LabelUsage[]) {
  const sorted = [...labels].sort((a, b) => b.bytes - a.bytes || a.label.localeCompare(b.label));
  const largest = sorted[0]?.bytes ?? 0;
  return sorted.map((label) => ({ ...label, fraction: largest ? label.bytes / largest : 0 }));
}
