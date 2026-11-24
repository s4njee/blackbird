import { createServer } from "node:http";
import { createRequire } from "node:module";
import { readFile, mkdir, mkdtemp, readdir } from "node:fs/promises";
import { homedir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { gunzipSync } from "node:zlib";

const directory = dirname(fileURLToPath(import.meta.url));
const require = createRequire(resolve(directory, "../../../web/ui/package.json"));
const { chromium, firefox } = require("@playwright/test");
const solid = require.resolve("solid-js/package.json");
const signals = dirname(createRequire(solid).resolve("@solidjs/signals"));
const out = process.env.RSTORRENT_SPIKE_OUTPUT || join(homedir(), ".cache/rstorrent-browser-spike");
await mkdir(out, { recursive: true });

const server = createServer(async (request, response) => {
  const path = new URL(request.url, "http://localhost").pathname;
  const fixed = new Map([
    ["/", join(directory, "table.html")],
    ["/table.mjs", join(directory, "table.mjs")],
    ["/solid.js", join(dirname(solid), "dist/solid.js")],
  ]);
  const file = fixed.get(path) ?? (/^\/signals\/[\w/-]+\.js$/.test(path) ? join(signals, path.slice(9)) : null);
  try {
    if (file === null) {
      response.writeHead(404).end();
      return;
    }
    response.writeHead(200, { "Content-Type": path === "/" ? "text/html" : "text/javascript" });
    response.end(await readFile(file));
  } catch {
    response.end();
  }
});
await new Promise((done) => server.listen(0, "127.0.0.1", done));
const url = `http://127.0.0.1:${server.address().port}`;

async function firefoxMemory(host, dumpDir, target) {
  const existing = new Set(await readdir(dumpDir));
  // Firefox on Linux handles signal 34 by writing a memory report to TMPDIR.
  process.kill(host.process().pid, 34);
  for (let attempts = 0; attempts < 50; attempts++) {
    const report = (await readdir(dumpDir)).find((name) =>
      name.startsWith("unified-memory-report-") && name.endsWith(".json.gz") && !existing.has(name));
    if (report) {
      const { reports } = JSON.parse(gunzipSync(await readFile(join(dumpDir, report))));
      const escaped = target.replaceAll("/", "\\");
      const content = reports.find(({ path }) => path.startsWith(`explicit/window-objects/top(${escaped},`));
      if (!content) throw new Error("Firefox memory report omitted the benchmark content process");
      const bytes = reports.filter(({ process, path, units }) => process === content.process && units === 0 &&
        (path.startsWith("explicit/js-non-window/") ||
          (path.startsWith("explicit/window-objects/") && /\/js-(?:zone|realm)\(/.test(path))))
        .reduce((sum, entry) => sum + entry.amount, 0);
      return bytes / 1048576;
    }
    await new Promise((done) => setTimeout(done, 200));
  }
  throw new Error("Firefox memory report timed out");
}

const counts = process.argv.length > 2 ? process.argv.slice(2).map(Number) : [50000];
try {
  for (const type of [chromium, firefox]) {
    const dumpDir = type === firefox ? await mkdtemp(join(out, "firefox-")) : null;
    const host = dumpDir ? await type.launchServer({ env: { ...process.env, TMPDIR: dumpDir } }) : null;
    const browser = host ? await type.connect(host.wsEndpoint()) : await type.launch();
    try {
      for (const count of counts) {
        for (const mode of ["objects", "columns"]) {
          const context = await browser.newContext({ viewport: { width: 1440, height: 1024 } });
          await context.tracing.start({ screenshots: false, snapshots: true });
          const page = await context.newPage();
          page.on("pageerror", (error) => console.error(error));
          const target = `${url}/?mode=${mode}&n=${count}`;
          await page.goto(target);
          await page.waitForFunction(() => typeof window.measureTable === "function");
          const result = await page.evaluate(({ mode, count }) => window.measureTable(mode, count), { mode, count });
          let heapMB;
          if (type === chromium) {
            const devtools = await context.newCDPSession(page);
            await devtools.send("HeapProfiler.collectGarbage");
            const memory = await devtools.send("Runtime.getHeapUsage");
            heapMB = (memory.usedSize + (memory.backingStorageSize ?? 0)) / 1048576;
          } else {
            heapMB = await firefoxMemory(host, dumpDir, target);
          }
          console.log(JSON.stringify({ browser: type.name(), version: browser.version(), ...result, heapMB }));
          await context.tracing.stop({ path: join(out, `${type.name()}-${mode}-${count}.zip`) });
          await context.close();
        }
      }
    } finally {
      await browser.close();
      await host?.close();
    }
  }
} finally {
  server.close();
}
