import { expect, test } from "@playwright/test";
import { execFileSync, spawn, type ChildProcess } from "node:child_process";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { account } from "./auth";
import { ready, rows, selected, sortByName } from "./table";

// This spec runs its own mock daemon and server so it can stop and restart them.
const mockPort = 15601;
const serverPort = 18083;
const base = `http://127.0.0.1:${serverPort}`;
const dir = mkdtempSync(join(tmpdir(), "rstorrent-reconnect-"));
const config = join(dir, "config.toml");
writeFileSync(config, `listen = "127.0.0.1:${serverPort}"
state_file = "state.json"
[daemon]
url = "scgi://127.0.0.1:${mockPort}"
[auth]
users_file = "users.toml"
sessions_file = "sessions.json"
[polling]
full = "1s"
global = "1s"
`);

let mock: ChildProcess | undefined;
let server: ChildProcess | undefined;

const startMock = () => (mock = spawn("../../target/release/blackbird-testkit", ["mock", "--torrents", "120", "--tcp", `127.0.0.1:${mockPort}`], { stdio: "ignore" }));
const startServer = () => (server = spawn("../bin/rstorrent-web", ["serve", "--config", config], { stdio: "ignore" }));
const stop = (p: ChildProcess | undefined) => new Promise<void>((done) => (p && p.exitCode === null ? (p.once("exit", () => done()), p.kill()) : done()));

async function up(url: string) {
  for (let i = 0; i < 100; i++) {
    try {
      if ((await fetch(url)).ok) return;
    } catch {
      // not yet
    }
    await new Promise((r) => setTimeout(r, 100));
  }
  throw new Error(`${url} never came up`);
}

test.beforeAll(async () => {
  execFileSync("../bin/rstorrent-web", ["user", "add", account.username, "--config", config, "--password-stdin"], { input: `${account.password}\n` });
  startMock();
  startServer();
  await up(`${base}/readyz`);
});

test.afterAll(async () => {
  await stop(server);
  await stop(mock);
});

test("recovers from a daemon restart and a server restart without a reload", async ({ page }) => {
  await page.goto(`${base}/?status=all&q=`);
  await page.getByLabel("User name").fill(account.username);
  await page.getByLabel("Password").fill(account.password);
  await page.getByRole("button", { name: "Sign in" }).click();
  await ready(page);
  await sortByName(page);
  await page.getByRole("button", { name: /^Seeding/ }).click();
  await rows(page).nth(1).click();
  await rows(page).nth(2).click({ modifiers: ["Control"] });
  await page.locator(".table-body").evaluate((el) => (el.scrollTop = 30));
  const banner = page.getByRole("alert");
  let reloads = 0;
  page.on("load", () => reloads++);

  // rtorrent goes away: the server says so, and the data stays, dimmed.
  await stop(mock);
  await expect(banner).toHaveText("Lost connection to rTorrent — retrying…", { timeout: 15_000 });
  await expect(page.locator(".main")).toHaveClass(/main-stale/);
  await expect(page.getByRole("button", { name: "Start" })).toBeDisabled();
  expect(await rows(page).count()).toBeGreaterThan(0);
  startMock();
  await expect(banner).toBeHidden({ timeout: 20_000 });

  // The server goes away: the browser notices on its own.
  await stop(server);
  await expect(banner).toHaveText("Lost connection to the server — retrying…", { timeout: 10_000 });
  startServer();
  await expect(banner).toBeHidden({ timeout: 25_000 });
  await ready(page);

  // Nothing was lost: filter, selection, scroll; and no page reload.
  await expect(page.getByRole("button", { name: /^Seeding/ })).toHaveAttribute("aria-pressed", "true");
  expect(await selected(page)).toBe(2);
  expect(await page.locator(".table-body").evaluate((el) => el.scrollTop)).toBe(30);
  expect(reloads).toBe(0);
});
