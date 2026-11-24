import { readdir, readFile, writeFile } from "node:fs/promises";
import { URL } from "node:url";
import { brotliCompressSync, gzipSync } from "node:zlib";

const assets = new URL("../dist/assets/", import.meta.url);

for (const entry of await readdir(assets, { withFileTypes: true })) {
  if (!entry.isFile() || !/\.(?:css|js)$/.test(entry.name)) continue;
  const input = await readFile(new URL(entry.name, assets));
  for (const [suffix, compress] of [["br", brotliCompressSync], ["gz", gzipSync]]) {
    const output = compress(input);
    if (output.length < input.length) {
      await writeFile(new URL(`${entry.name}.${suffix}`, assets), output);
    }
  }
}
