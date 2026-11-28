// The default download folder and the volume it lives on, for the sidebar
// footer and the Add dialog's destination.
import { api } from "./api";
import type { Settings, Volume } from "./live/protocol";

let defaultDir: Promise<string> | null = null;

/** rtorrent's directory.default, fetched once per page. */
export function defaultDirectory(): Promise<string> {
  defaultDir ??= api<Settings>("settings")
    .then((s) => (typeof s.values["directory.default"] === "string" ? (s.values["directory.default"] as string) : ""))
    .catch(() => {
      defaultDir = null;
      return "";
    });
  return defaultDir;
}

export function setDefaultDirectory(path: string) {
  defaultDir = Promise.resolve(path);
}

/** Whether a path is a folder or its descendant. */
export function inside(path: string, root: string): boolean {
  const r = root.endsWith("/") ? root : `${root}/`;
  return path === root || path.startsWith(r);
}

/** The volume holding a directory: the configured volume with the longest matching path. */
export function volumeFor(volumes: readonly Volume[], directory: string): Volume | null {
  if (!directory) return volumes.length === 1 ? volumes[0] : null;
  let best: Volume | null = null;
  for (const v of volumes) if (inside(directory, v.path) && (!best || v.path.length > best.path.length)) best = v;
  return best;
}

export type Pressure = "ok" | "warn" | "error";

/** Fill colour by how full the volume is: warn from 75%, error from 90%. */
export function pressure(used: number): Pressure {
  return used >= 0.9 ? "error" : used >= 0.75 ? "warn" : "ok";
}
