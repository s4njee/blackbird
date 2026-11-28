import { expect, test, type Page } from "@playwright/test";
import fs from "node:fs";
import { downloads } from "../playwright.config";
import { signIn } from "./auth";
import { serious } from "./axe";
import { ready, rows, selected, sortByName } from "./table";
import { addFile, addMagnets, cleanUp, hashFor } from "./torrents";

const names = ["e2e-remove-a", "e2e-remove-b", "e2e-remove-c", "e2e-remove-d"];
const selectedName = (page: Page) => page.locator(".row-selected .cell-name");

test("Remove confirms with Don't ask again; the selection moves on (E19.6)", async ({ page }) => {
  await signIn(page, "/");
  await addMagnets(page, names);
  try {
    await page.getByPlaceholder("Filter torrents…").fill("e2e-remove");
    await expect(rows(page)).toHaveCount(4);
    await sortByName(page);
    await rows(page).nth(1).click();
    await page.locator(".table-body").focus();

    await page.keyboard.press("Delete");
    const dialog = page.getByRole("dialog", { name: "Remove 1 torrent?" });
    await expect(dialog).toContainText("the data");
    await dialog.getByRole("button", { name: "Cancel" }).click();
    await expect(rows(page)).toHaveCount(4);

    await page.getByRole("button", { name: "Remove", exact: true }).click();
    await dialog.getByLabel("Ask before removing").uncheck();
    await dialog.getByRole("button", { name: "Remove", exact: true }).click();
    await expect(rows(page)).toHaveCount(3);
    await expect(selectedName(page)).toHaveText(names[2]);

    // Told not to ask: Del removes at once, and the last row hands the selection up.
    await page.locator(".table-body").focus();
    await page.keyboard.press("End");
    await expect(selectedName(page)).toHaveText(names[3]);
    await page.keyboard.press("Delete");
    await expect(page.getByRole("dialog")).toBeHidden();
    await expect(rows(page)).toHaveCount(2);
    await expect(selectedName(page)).toHaveText(names[2]);

    // Settings › Interface turns the question back on.
    await page.goto("/settings/interface");
    await expect(page.getByLabel("Ask before removing")).not.toBeChecked();
    await page.getByLabel("Ask before removing").check();
  } finally {
    await cleanUp(page, names.map(hashFor));
  }
});

test("Remove + data always confirms, lists what goes, and deletes it (E19.6)", async ({ page }) => {
  const name = "e2e-remove-data";
  await signIn(page, "/");
  const hash = await addFile(page, name, { directory: downloads, start: false });
  fs.writeFileSync(`${downloads}/${name}`, Buffer.alloc(40_000, 2));
  try {
    await page.getByPlaceholder("Filter torrents…").fill(name);
    await expect(rows(page)).toHaveCount(1);
    await rows(page).first().click();
    await page.locator(".table-body").focus();
    await page.keyboard.press("Shift+Delete");
    const dialog = page.getByRole("dialog", { name: "Remove 1 torrent and its data?" });
    await expect(dialog).toContainText("This deletes 39.1 KiB from disk.");
    await expect(dialog.getByRole("list", { name: "Data to delete" })).toHaveText(`${downloads}/${name}`);
    const confirm = dialog.getByRole("button", { name: "Remove + delete data" });
    await expect(confirm).toHaveClass(/button-danger/);
    await confirm.click();
    await expect(dialog).toBeHidden();
    await expect(rows(page)).toHaveCount(0);
    await expect.poll(() => fs.existsSync(`${downloads}/${name}`)).toBe(false);
  } finally {
    await cleanUp(page, [hash]);
    fs.rmSync(`${downloads}/${name}`, { force: true });
  }
});

test("Remove + data names five paths and refuses data outside the roots (E19.6)", async ({ page }) => {
  await signIn(page, "/");
  await ready(page);
  await sortByName(page);
  await rows(page).first().click();
  await rows(page).nth(6).click({ modifiers: ["Shift"] });
  expect(await selected(page)).toBe(7);
  await rows(page).first().click({ button: "right" });
  await page.getByRole("menuitem", { name: /Remove \+ data/ }).click();
  const dialog = page.getByRole("dialog", { name: "Remove 7 torrents and their data?" });
  const list = dialog.getByRole("list", { name: "Data to delete" });
  await expect(list.locator("li")).toHaveCount(6);
  await expect(list.locator("li").last()).toHaveText("and 2 more");
  expect(await serious(page, ".modal")).toEqual([]);
  await dialog.getByRole("button", { name: "Remove + delete data" }).click();
  await expect(page.locator(".toast-error")).toContainText("7 failed: the path is outside the configured download roots");
  expect(await selected(page)).toBe(7);
  await expect(rows(page).first()).toBeVisible();
});
