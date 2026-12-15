import { toast } from "../components/Toast";
import { api, ApiError } from "./api";

export const isArchive = (path: string) => /\.(zip|rar|r\d\d)$/i.test(path);

export async function requestExtraction(hash: string, indexes: number[] = []) {
  try {
    await api(`torrents/${hash}/extract`, { method: "POST", body: { indexes } });
    toast("info", "Extraction queued. See Settings → AutoExtract for progress.");
  } catch (error) {
    toast("error", error instanceof ApiError ? error.message : "Extraction could not be queued.");
  }
}
