import { expect, test } from "@playwright/test";
import type { TorrentHistory, TrafficReport } from "../src/lib/live/protocol";
import { signIn } from "./auth";
import { addFile, call, cleanUp } from "./torrents";

test("opens saved traffic and filters torrent history after removal", async ({ page }) => {
  await signIn(page, "/stats");
  await expect(page.getByRole("heading", { name: "Statistics" })).toBeVisible();
  await page.getByRole("link", { name: "Traffic", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Traffic", exact: true })).toBeVisible();
  await expect.poll(async () => (await call<TrafficReport>(page, "GET", "traffic")).since).toBeTruthy();
  await page.getByRole("combobox", { name: "Period" }).selectOption("month");
  await page.getByRole("combobox", { name: "Scope" }).selectOption("tracker");
  await expect(page.getByText("These are estimates", { exact: false })).toBeVisible();

  await page.getByRole("link", { name: "Torrent History" }).click();
  const name = "e2e-activity-added-removed";
  const hash = await addFile(page, name, { label: "Archive fixture", start: false });
  try {
    await page.getByRole("textbox", { name: "Search history" }).fill(name);
    await expect.poll(async () => (await call<TorrentHistory>(page, "GET", `torrent-history?q=${name}`)).total,
      { timeout: 12_000 }).toBe(1);
    await page.getByRole("button", { name: "Refresh" }).click();
    await expect(page.getByRole("row").filter({ hasText: name })).toContainText("Archive fixture");
    await expect(page.getByRole("button", { name: "Open torrent" })).toBeVisible();

    await cleanUp(page, [hash]);
    await expect.poll(async () => (await call<TorrentHistory>(page, "GET", `torrent-history?kind=removed&q=${name}`)).total,
      { timeout: 12_000 }).toBe(1);
    await page.reload();
    await page.getByRole("textbox", { name: "Search history" }).fill(name);
    await page.getByRole("combobox", { name: "Event" }).selectOption("removed");
    await expect(page.getByRole("row").filter({ hasText: name })).toContainText("Removed");
    await expect(page.getByRole("button", { name: "Open torrent" })).toHaveCount(0);
    const url = await page.getByRole("link", { name: "Export CSV" }).getAttribute("href");
    const csv = await page.request.get(url!);
    expect(await csv.text()).toContain(`removed,${hash},${name},Archive fixture`);
  } finally {
    await cleanUp(page, [hash]).catch(() => undefined);
  }
});
