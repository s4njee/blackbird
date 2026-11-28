import { expect, test, type Page } from "@playwright/test";
import fs from "node:fs";
import { downloads } from "../playwright.config";
import { signIn } from "./auth";
import { serious } from "./axe";
import { ready, rows } from "./table";
import { addFile, cleanUp } from "./torrents";

const dialog = (page: Page) => page.getByRole("dialog", { name: /^Move \d+ torrents?$/ });
const toast = (page: Page, text: string | RegExp) => page.locator(".toast").filter({ hasText: text });

test("move data within the download roots, with progress toasts (E19.4)", async ({ page }) => {
  const name = "e2e-move-file";
  await signIn(page, "/");
  const hash = await addFile(page, name, { directory: downloads, start: false });
  fs.writeFileSync(`${downloads}/${name}`, Buffer.alloc(40_000, 1));
  try {
    await page.getByPlaceholder("Filter torrents…").fill(name);
    await expect(rows(page)).toHaveCount(1);
    await rows(page).first().click();
    await page.getByRole("button", { name: "Move data" }).click();
    await expect(dialog(page)).toContainText("1 torrent · 39.1 KiB");
    const field = dialog(page).getByLabel("Destination folder");
    await expect(field).toHaveValue(downloads);
    await expect(dialog(page).getByLabel("Move existing data")).toBeChecked();
    await expect(dialog(page)).toContainText(`Inside ${downloads}`);
    expect(await serious(page, ".modal")).toEqual([]);

    // Suggestions come from the server, inside the roots.
    await field.fill(`${downloads}/ar`);
    await expect(dialog(page).locator(`datalist option[value="${downloads}/archive"]`)).toHaveCount(1);
    await field.fill("archive");
    await expect(dialog(page).getByText("Use an absolute path, starting with /")).toBeVisible();
    await field.fill("/srv/elsewhere");
    await expect(dialog(page).getByText(`Data can only move inside ${downloads}`)).toBeVisible();
    await dialog(page).getByRole("button", { name: "Move" }).click();
    await expect(dialog(page)).toBeVisible();
    await field.fill(`${downloads}/archive`);
    await dialog(page).getByRole("button", { name: "Move" }).click();
    await expect(dialog(page)).toBeHidden();
    await expect(toast(page, `${name}: Moving to ${downloads}/archive`)).toBeVisible();
    await expect(toast(page, `${name}: Moved to ${downloads}/archive`)).toBeVisible();
    expect(fs.existsSync(`${downloads}/archive/${name}`)).toBe(true);
    expect(fs.existsSync(`${downloads}/${name}`)).toBe(false);
    await page.getByPlaceholder("Filter torrents…").fill(`path:${downloads}/archive`);
    await expect(rows(page)).toHaveCount(1);
  } finally {
    await cleanUp(page, [hash]);
    fs.rmSync(`${downloads}/archive/${name}`, { force: true });
    fs.rmSync(`${downloads}/${name}`, { force: true });
  }
});

test("data the server can't reach fails; moving only the directory works (E19.4)", async ({ page }) => {
  await signIn(page, "/");
  await ready(page);
  await page.getByPlaceholder("Filter torrents…").fill("path:/downloads/");
  await rows(page).first().click();
  const name = (await rows(page).first().locator(".cell-name").textContent())!;

  await page.getByRole("button", { name: "Move data" }).click();
  await dialog(page).getByLabel("Destination folder").fill(`${downloads}/archive`);
  await dialog(page).getByRole("button", { name: "Move" }).click();
  await expect(page.locator(".toast-error")).toContainText("1 failed: the path is outside the configured download roots");

  // Only rtorrent's directory: no files move, so any absolute folder will do.
  await page.getByRole("button", { name: "Move data" }).click();
  await dialog(page).getByLabel("Move existing data").uncheck();
  await expect(dialog(page)).toContainText("Only rtorrent's directory changes");
  await dialog(page).getByLabel("Destination folder").fill("/downloads/e2e-moved");
  await dialog(page).getByRole("button", { name: "Move" }).click();
  await expect(toast(page, `${name}: Moved to /downloads/e2e-moved`)).toBeVisible();
});
