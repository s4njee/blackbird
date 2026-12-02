import { expect, test } from "@playwright/test";
import { downloads } from "../playwright.config";
import { signIn } from "./auth";
import { serious } from "./axe";
import { ready } from "./table";
import { call, cleanUp, torrentFile, upload } from "./torrents";

test("the incomplete folder, a label's own, and where new torrents go (E31.3)", async ({ page }) => {
  await signIn(page, "/settings/directories");
  const field = page.getByRole("textbox", { name: "Keep incomplete downloads in" });
  const save = page.getByRole("button", { name: "Save", exact: true });
  const results = page.getByRole("list", { name: "Save results" });

  // Only inside a download root.
  await field.fill("/elsewhere/incomplete");
  await save.click();
  await expect(results).toContainText("Keep incomplete downloads in · the incomplete folder must be inside a download root");
  await field.fill(`${downloads}/incomplete`);
  await save.click();
  await expect(results).toContainText("Keep incomplete downloads in · Saved");
  await page.reload();
  await expect(field).toHaveValue(`${downloads}/incomplete`);
  expect(await serious(page, ".settings-content")).toEqual([]);

  const before = await call<{ labelPaths?: Record<string, string>; labelIncomplete?: Record<string, string> }>(page, "GET", "prefs");
  const name = "e2e-incomplete";
  const { data, hash } = torrentFile(name, 30_000);
  try {
    // A label with its own folder for unfinished downloads.
    await page.goto("/settings/labels");
    const labels = page.getByRole("combobox", { name: "Label", exact: true });
    const label = (await labels.locator("option").nth(1).getAttribute("value"))!;
    await labels.selectOption(label);
    await page.getByRole("textbox", { name: "Default save path" }).fill(`${downloads}/finished-e2e`);
    await page.getByRole("textbox", { name: "Incomplete downloads in" }).fill(`${downloads}/incomplete-e2e`);
    await page.getByRole("button", { name: "Save label" }).click();
    await expect(page.getByText("Label saved.")).toBeVisible();
    await page.reload();
    await labels.selectOption(label);
    await expect(page.getByRole("textbox", { name: "Incomplete downloads in" })).toHaveValue(`${downloads}/incomplete-e2e`);

    // The Add dialog says where it goes first.
    await page.goto("/");
    await ready(page);
    await page.getByRole("button", { name: "Add torrent" }).click();
    const dialog = page.getByRole("dialog");
    await dialog.getByRole("combobox", { name: "Label" }).selectOption(label);
    await expect(dialog.getByText(`Downloads into ${downloads}/incomplete-e2e first; rtorrent moves it here when it finishes.`)).toBeVisible();
    await expect(dialog.getByLabel("Destination", { exact: true })).toHaveValue(`${downloads}/finished-e2e`);
    await page.keyboard.press("Escape");

    // Added without a chosen folder: it loads into the label's incomplete folder.
    await upload(page, name, data, { label, start: false });
    await expect.poll(async () => (await call<{ directory?: string }>(page, "GET", `torrents/${hash}/general`)).directory, { timeout: 10_000 })
      .toBe(`${downloads}/incomplete-e2e`);
  } finally {
    await cleanUp(page, [hash]).catch(() => undefined);
    await call(page, "PATCH", "prefs", { labelPaths: before.labelPaths ?? {}, labelIncomplete: before.labelIncomplete ?? {} });
    await call(page, "PATCH", "settings", { values: { "rstorrent.incomplete_dir": "" } });
  }
});
