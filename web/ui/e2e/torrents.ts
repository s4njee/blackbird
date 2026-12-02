import { createHash } from "node:crypto";
import type { Page } from "@playwright/test";

/** A stable 40-digit info hash for a test torrent's name. */
export function hashFor(name: string): string {
  return createHash("sha1").update(name).digest("hex").toUpperCase();
}

export function magnet(name: string): string {
  return `magnet:?xt=urn:btih:${hashFor(name)}&dn=${encodeURIComponent(name)}`;
}

function bencode(value: unknown): Buffer {
  if (typeof value === "number") return Buffer.from(`i${value}e`);
  if (typeof value === "string") return Buffer.concat([Buffer.from(`${Buffer.byteLength(value)}:`), Buffer.from(value)]);
  if (Buffer.isBuffer(value)) return Buffer.concat([Buffer.from(`${value.length}:`), value]);
  if (Array.isArray(value)) return Buffer.concat([Buffer.from("l"), ...value.map(bencode), Buffer.from("e")]);
  const entries = Object.entries(value as Record<string, unknown>).sort(([a], [b]) => (a < b ? -1 : 1));
  return Buffer.concat([Buffer.from("d"), ...entries.flatMap(([k, v]) => [bencode(k), bencode(v)]), Buffer.from("e")]);
}

/** A single-file .torrent; its info hash is the SHA-1 of the bencoded info. */
export function torrentFile(name: string, length = 40_000, extra: Record<string, unknown> = {}): { data: Buffer; hash: string } {
  const pieceLength = 16_384;
  const pieces = Buffer.alloc(Math.ceil(length / pieceLength) * 20, 7);
  const info = { length, name, "piece length": pieceLength, pieces };
  const data = bencode({ announce: "https://tracker.e2e.example/announce", ...extra, info });
  return { data, hash: createHash("sha1").update(bencode(info)).digest("hex").toUpperCase() };
}

/** A multi-file .torrent with `count` files spread over 20 folders. */
export function multiFileTorrent(name: string, count: number): { data: Buffer; hash: string } {
  const pieceLength = 262_144;
  const files = Array.from({ length: count }, (_, i) => ({ length: 1000 + (i % 7) * 100, path: [`folder${String(i % 20).padStart(2, "0")}`, `file${String(i).padStart(5, "0")}.bin`] }));
  const total = files.reduce((n, f) => n + f.length, 0);
  const info = { files, name, "piece length": pieceLength, pieces: Buffer.alloc(Math.ceil(total / pieceLength) * 20, 3) };
  return { data: bencode({ info }), hash: createHash("sha1").update(bencode(info)).digest("hex").toUpperCase() };
}

/** Uploads raw .torrent bytes through the multipart API. */
export async function upload(page: Page, name: string, data: Buffer, options: Record<string, unknown> = { start: false }) {
  await page.evaluate(
    async ({ bytes, name, options }) => {
      const session = await (await fetch("/api/v1/session")).json();
      const form = new FormData();
      form.append("options", JSON.stringify(options));
      form.append("files", new Blob([new Uint8Array(bytes)]), `${name}.torrent`);
      const response = await fetch("/api/v1/torrents", { method: "POST", headers: { "X-CSRF-Token": session.csrfToken }, body: form });
      const result = await response.json();
      if (!result.accepted?.length) throw new Error(JSON.stringify(result));
    },
    { bytes: [...data], name, options },
  );
}

/** Calls the API from the signed-in page, with its CSRF token. */
export async function call<T>(page: Page, method: string, path: string, body?: unknown): Promise<T> {
  return page.evaluate(
    async ({ method, path, body }) => {
      const session = await (await fetch("/api/v1/session")).json();
      const response = await fetch(`/api/v1/${path}`, {
        method,
        headers: { "Content-Type": "application/json", "X-CSRF-Token": session.csrfToken },
        body: body === undefined ? undefined : JSON.stringify(body),
      });
      return response.json();
    },
    { method, path, body },
  ) as Promise<T>;
}

export async function addMagnets(page: Page, names: string[], options: Record<string, unknown> = {}) {
  return call<{ accepted: string[]; failed: { source: string; fault: string }[] }>(page, "POST", "torrents", { uris: names.map(magnet), options: { start: false, ...options } });
}

/** Uploads a .torrent through the multipart API. */
export async function addFile(page: Page, name: string, options: Record<string, unknown>) {
  const { data, hash } = torrentFile(name);
  await page.evaluate(
    async ({ bytes, name, options }) => {
      const session = await (await fetch("/api/v1/session")).json();
      const form = new FormData();
      form.append("options", JSON.stringify(options));
      form.append("files", new Blob([new Uint8Array(bytes)]), `${name}.torrent`);
      const response = await fetch("/api/v1/torrents", { method: "POST", headers: { "X-CSRF-Token": session.csrfToken }, body: form });
      const result = await response.json();
      if (!result.accepted?.length) throw new Error(JSON.stringify(result));
    },
    { bytes: [...data], name, options },
  );
  return hash;
}

/** Removes test torrents (never their data); unknown hashes are ignored. */
export async function cleanUp(page: Page, hashes: string[]) {
  if (hashes.length) await call(page, "POST", "torrents/remove", { hashes, withData: false });
}
