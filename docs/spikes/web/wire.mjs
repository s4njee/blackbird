import { spawn, spawnSync } from "node:child_process";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import { readFile, writeFile, mkdir } from "node:fs/promises";
import { homedir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";

const directory = dirname(fileURLToPath(import.meta.url));
const web = resolve(directory, "../../../web");
const { chromium, firefox } = createRequire(join(web, "ui/package.json"))("@playwright/test");
const msgpack = createRequire(import.meta.url).resolve("@msgpack/msgpack");
const msgpackBundle = resolve(dirname(msgpack), "../dist.umd/msgpack.min.js");
const out = process.env.BLACKBIRD_SPIKE_OUTPUT || join(homedir(), ".cache/rstorrent-wire-spike");
await mkdir(out, { recursive: true });

function go(args, cwd) {
  const result = spawnSync("go", args, { cwd, stdio: "inherit" });
  if (result.status !== 0) throw new Error(`go ${args.join(" ")} did not succeed`);
}

const daemon = join(out, "fakelive");
go(["build", "-o", daemon, "./cmd/fakelive"], web);

async function capture(count) {
  const child = spawn(daemon, ["--port", "0", "--torrents", String(count), "--churn", "500"]);
  const exited = new Promise((done) => child.once("exit", done));
  const reader = createInterface({ input: child.stderr });
  try {
    const port = await new Promise((done, fail) => {
      const alarm = setTimeout(() => fail(new Error("fakelive startup timed out")), 5000);
      reader.once("line", (line) => {
        clearTimeout(alarm);
        const match = line.match(/127\.0\.0\.1:(\d+)/);
        if (match) done(match[1]);
        else fail(new Error(line));
      });
      child.once("error", fail);
    });
    const frames = await new Promise((done, fail) => {
      const ws = new WebSocket(`ws://127.0.0.1:${port}/api/live`);
      const alarm = setTimeout(() => {
        ws.close();
        fail(new Error("live capture timed out"));
      }, 15000);
      const captured = {};
      ws.addEventListener("message", ({ data }) => {
        const frame = JSON.parse(data);
        if (frame.t === "snapshot" || frame.t === "delta") captured[frame.t] = data;
        if (captured.snapshot && captured.delta) {
          clearTimeout(alarm);
          ws.close();
          done(captured);
        }
      });
    });
    return Promise.all(Object.entries(frames).map(async ([type, data]) => {
      const path = join(out, `${type}-${count}`);
      await writeFile(path, data);
      return path;
    }));
  } finally {
    reader.close();
    child.kill();
    await exited;
  }
}

const paths = [...await capture(10000), ...await capture(50000)];
go(["run", "./cmd/wire", ...paths], directory);
const payloads = paths.map((file) => file.split("/").at(-1));
const files = new Map([["/msgpack.js", msgpackBundle]]);
for (const path of paths) {
  for (const extension of ["json", "msgpack"]) files.set(`/${path.split("/").at(-1)}.${extension}`, `${path}.${extension}`);
}

const server = createServer(async (request, response) => {
  try {
    if (request.url === "/") {
      response.writeHead(200, { "Content-Type": "text/html" });
      response.end('<!doctype html><script src="/msgpack.js"></script>');
      return;
    }
    const file = files.get(request.url);
    if (!file) {
      response.writeHead(404).end();
      return;
    }
    const content = await readFile(file);
    response.writeHead(200, { "Content-Type": file === msgpackBundle ? "text/javascript" : "application/octet-stream" });
    response.end(content);
  } catch (error) {
    console.error(error);
    response.writeHead(500).end();
  }
});
await new Promise((done) => server.listen(0, "127.0.0.1", done));

try {
  for (const type of [chromium, firefox]) {
    const browser = await type.launch();
    try {
      const page = await browser.newPage();
      await page.goto(`http://127.0.0.1:${server.address().port}/`);
      for (const payload of payloads) {
        const result = await page.evaluate(async (payload) => {
          const [json, messagePack] = await Promise.all(
            ["json", "msgpack"].map(async (type) => new Uint8Array(await (await fetch(`/${payload}.${type}`)).arrayBuffer())),
          );
          const utf8 = new TextDecoder();
          const parse = () => JSON.parse(utf8.decode(json));
          const unpack = () => window.MessagePack.decode(messagePack);
          const a = parse();
          const b = unpack();
          if (JSON.stringify(a) !== JSON.stringify(b)) throw new Error("decoded frames differ");
          function samples(fn) {
            const times = [];
            // Time batches so this also works where Firefox rounds individual timestamps.
            for (let i = 0; i < 12; i++) {
              const before = performance.now();
              for (let j = 0; j < 5; j++) fn();
              times.push((performance.now() - before) / 5);
            }
            times.sort((a, b) => a - b);
            return Number(((times[5] + times[6]) / 2).toFixed(2));
          }
          return { jsonMs: samples(parse), msgpackMs: samples(unpack) };
        }, payload);
        console.log(JSON.stringify({ browser: type.name(), version: browser.version(), payload, ...result }));
      }
    } finally {
      await browser.close();
    }
  }
} finally {
  server.close();
}
