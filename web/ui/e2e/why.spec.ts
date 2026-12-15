import { expect, test, type Page } from "@playwright/test";
import { signIn } from "./auth";
import { serious } from "./axe";
import { ready, rows, sortBy } from "./table";
import { call, cleanUp, torrentFile, upload } from "./torrents";

const detail = (page: Page) => page.locator(".detail");
const answers = (page: Page) => detail(page).getByRole("list", { name: "Why isn't it downloading?" }).getByRole("listitem");
const tab = (page: Page, name: string) => detail(page).getByRole("tab", { name, exact: true });
const group = (page: Page, name: string) => page.getByRole("list", { name: "Status" }).getByRole("button", { name: new RegExp(`^${name} [\\d,]+$`) });

async function setSettings(page: Page, values: Record<string, unknown>) {
  const result = await call<{ failed: unknown[] }>(page, "PATCH", "settings", { values });
  expect(result.failed).toEqual([]);
}

/** Selects the first row of a status view. */
async function firstOf(page: Page, status: string) {
  await group(page, status).click();
  await expect(rows(page).first()).toBeVisible();
  await rows(page).first().click();
}

test("the Why? tab explains each state and offers the fix (E30.3)", async ({ page }) => {
  const name = "e2e-why";
  const { data, hash } = torrentFile(name, 40_000);
  await signIn(page, "/");
  await ready(page);
  await upload(page, name, data);
  const { values: before } = await call<{ values: Record<string, unknown> }>(page, "GET", "settings");
  const queue = {
    "rstorrent.queue.enabled": before["rstorrent.queue.enabled"],
    "rstorrent.queue.max_downloads": before["rstorrent.queue.max_downloads"],
    "rstorrent.queue.max_seeds": before["rstorrent.queue.max_seeds"],
    "rstorrent.queue.slow_kib": before["rstorrent.queue.slow_kib"],
    "rstorrent.queue.slow_minutes": before["rstorrent.queue.slow_minutes"],
  };
  await setSettings(page, { ...queue, "rstorrent.queue.enabled": true, "rstorrent.queue.max_downloads": 1 });
  try {
    // Stopped: the fix is Start, and starting it changes the answer.
    await page.getByPlaceholder("Filter torrents…").fill(name);
    await expect(rows(page)).toHaveCount(1);
    await rows(page).first().click();
    await tab(page, "Why?").click();
    await expect(answers(page).first()).toContainText("Blocking");
    await expect(answers(page).first()).toContainText("Stopped. Start it to download.");
    expect(await serious(page, ".detail")).toEqual([]);
    await answers(page).first().getByRole("button", { name: "Start" }).click();
    await expect(answers(page).first()).not.toContainText("Stopped.");
    // The queue is full, so Start queues it until Force start skips the queue.
    await expect(answers(page).first()).toContainText("Waiting in the queue");
    await expect(answers(page).first().getByRole("button", { name: "Force start" })).toBeVisible();
    await answers(page).first().getByRole("button", { name: "Force start" }).click();
    await expect(answers(page).first()).not.toContainText("Waiting in the queue");
    // The mock has no seeds for it yet, whether or not a peer is connected.
    await expect(answers(page).first()).toContainText(/Warning(Connected to \d+ peers, but none of them has a complete copy|No peers are connected)/);
    // Every file skipped: the fix opens the Files tab.
    await call(page, "POST", `torrents/${hash}/files/priority`, { indexes: [0], priority: "skip" });
    const skipped = answers(page).filter({ hasText: "Every file is set to Skip" });
    await expect(skipped).toHaveCount(1);
    await skipped.getByRole("button", { name: "Open Files" }).click();
    await expect(tab(page, "Files")).toHaveAttribute("aria-selected", "true");
    await tab(page, "Why?").click();
    await page.getByPlaceholder("Filter torrents…").fill("");

    // Queued: Force start skips the queue.
    await firstOf(page, "Queued");
    await expect(answers(page).first()).toContainText("Waiting in the queue");
    await expect(answers(page).first().getByRole("button", { name: "Force start" })).toBeVisible();

    // Seeding normally: nothing is wrong.
    await firstOf(page, "Seeding");
    await expect(answers(page)).toHaveCount(1);
    await expect(answers(page).first()).toContainText("OK");
    await expect(answers(page).first()).toContainText(/^OKFinished and seeding/);

    // Downloading normally: says so, with its rate and ETA. Other specs leave
    // limits behind, so clear them first.
    await setSettings(page, { ...queue, "rstorrent.queue.enabled": false });
    await setSettings(page, { "rstorrent.alt.schedule": "", "rstorrent.alt.enabled": false });
    await setSettings(page, { "throttle.global_down.max_rate": 0 });
    // Sort by highest download rate so the first rows are actively downloading.
    await sortBy(page, "Down");
    await sortBy(page, "Down");
    await expect(page.getByRole("columnheader", { name: "Down", exact: true })).toHaveAttribute("aria-sort", "descending");
    await group(page, "Downloading").click();
    await expect(rows(page).first()).toBeVisible();
    const downloading = answers(page).filter({ hasText: /^OKDownloading at/ });
    let found = false;
    for (let i = 0; i < Math.min(await rows(page).count(), 8) && !found; i++) {
      await rows(page).nth(i).click();
      found = await downloading.waitFor({ timeout: 2000 }).then(() => true, () => false);
    }
    expect(found).toBe(true);
    await expect(answers(page)).toHaveCount(1);
    await expect(downloading).toContainText(/Downloading at [\d.]+ [KMG]?i?B\/s; about \d+[smhd]/);

    // A download limit in use: the fix opens Settings › Bandwidth.
    await setSettings(page, { "throttle.global_down.max_rate": 1 });
    const limited = answers(page).filter({ hasText: "The global download limit of 1.00 KiB/s is in use" });
    await expect(limited).toHaveCount(1);
    await expect(limited).toContainText("Warning");
    await limited.getByRole("link", { name: "Bandwidth settings" }).click();
    await expect(page).toHaveURL(/\/settings\/bandwidth$/);
    await page.goBack();
  } finally {
    await setSettings(page, queue);
    await setSettings(page, { "rstorrent.alt.schedule": before["rstorrent.alt.schedule"], "rstorrent.alt.enabled": before["rstorrent.alt.enabled"] });
    await setSettings(page, { "throttle.global_down.max_rate": before["throttle.global_down.max_rate"] });
    // Leave General as the remembered tab for the other specs.
    await tab(page, "General").click();
    await cleanUp(page, [hash]);
  }
});
