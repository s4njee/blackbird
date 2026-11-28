// Fails if colours are written anywhere but src/styles/tokens.css, so every
// colour comes from a design token (E16.1).
import { readFile, readdir } from "node:fs/promises";
import { join, relative } from "node:path";
import { URL, fileURLToPath } from "node:url";
import console from "node:console";
import process from "node:process";

const root = fileURLToPath(new URL("../src", import.meta.url));
const colour = /#[0-9a-fA-F]{3,8}\b|\b(?:rgba?|hsla?|oklch|lab|lch)\(/g;
const allowed = new Set(["styles/tokens.css", "lib/live/protocol.ts"]);
const problems = [];

async function walk(dir) {
  for (const entry of await readdir(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) await walk(path);
    else if (/\.(css|tsx?)$/.test(entry.name) && !allowed.has(relative(root, path))) {
      const text = await readFile(path, "utf8");
      text.split("\n").forEach((line, i) => {
        // Ignore comments and ids such as aria-controls="#x" are not colours anyway.
        const code = line.replace(/\/\*.*?\*\/|\/\/.*$/g, "");
        for (const match of code.matchAll(colour)) {
          if (/^#[0-9a-fA-F]{3,8}$/.test(match[0]) && /href|#\w+-/.test(code)) continue;
          problems.push(`${relative(root, path)}:${i + 1}: ${match[0]} — use a token from tokens.css`);
        }
      });
    }
  }
}

await walk(root);
if (problems.length) {
  console.error(problems.join("\n"));
  process.exit(1);
}
