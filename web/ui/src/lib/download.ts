// Downloading torrent data from the browser (E32.1). Each download is
// checked first (?check=1), so a refusal shows as a message instead of the
// browser saving the error as a file.
import { toast } from "../components/Toast";
import { api, apiUrl, ApiError } from "./api";
import type { File } from "./live/protocol";

async function start(path: string) {
  try {
    await api<void>(`${path}${path.includes("?") ? "&" : "?"}check=1`);
  } catch (error) {
    toast("error", error instanceof ApiError ? error.message : "The download couldn't start.");
    return;
  }
  const link = document.createElement("a");
  link.href = apiUrl(path);
  link.download = "";
  link.hidden = true;
  document.body.append(link);
  link.click();
  link.remove();
}

/** One file, by its index in the torrent. */
export function downloadFile(hash: string, index: number) {
  return start(`torrents/${hash}/files/${index}/data`);
}

/** A folder of the torrent ("" for all of it) as a zip. */
export function downloadFolder(hash: string, folder = "") {
  return start(`torrents/${hash}/data.zip${folder ? `?folder=${encodeURIComponent(folder)}` : ""}`);
}

/** The whole torrent: its file when it has one, else a zip. */
export async function downloadTorrent(hash: string) {
  try {
    const files = await api<File[]>(`torrents/${hash}/files`);
    if (files.length === 1 && !files[0].path.includes("/")) return downloadFile(hash, 0);
  } catch {
    // The zip's own check explains what's wrong.
  }
  return downloadFolder(hash);
}
