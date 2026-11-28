import type { GlobalData, Stats, Volume } from "../../lib/live/protocol";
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
