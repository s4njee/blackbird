import { expect, test } from "@playwright/test";
import { signIn } from "./auth";
import { ready, rows, selected, sortByName } from "./table";

test("shortcuts, and none while typing", async ({ page }) => {
  await signIn(page, "/");
  await ready(page);
  await sortByName(page);
  await page.locator(".table-body").focus();
  await page.keyboard.press("/");
  await expect(page.getByPlaceholder("Filter torrents…")).toBeFocused();
  // Typing in the filter doesn't trigger shortcuts.
  await page.keyboard.type("? a");
  await expect(page.getByRole("dialog", { name: "Keyboard shortcuts" })).toBeHidden();
  await page.keyboard.press("Escape");
  await expect(page.getByPlaceholder("Filter torrents…")).toHaveValue("");
  await expect(page.locator(".table-body")).toBeFocused();

  await page.keyboard.press("?");
  await expect(page.getByRole("dialog", { name: "Keyboard shortcuts" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toBeHidden();

  // Space pauses a running selection.
  await page.getByRole("button", { name: /^Downloading/ }).click();
  await expect(rows(page).first()).toBeVisible();
  await rows(page).first().click();
  expect(await selected(page)).toBe(1);
  const name = (await rows(page).first().locator(".cell-name").textContent())!;
  await page.locator(".table-body").focus();
  await page.keyboard.press(" ");
  await page.getByRole("list", { name: "Status" }).getByRole("button", { name: /^All [\d,]+$/ }).click();
  await page.getByPlaceholder("Filter torrents…").fill(name);
  await expect(rows(page).filter({ hasText: name }).first().locator(".cell-status")).toHaveText("Stopped");
  await page.getByPlaceholder("Filter torrents…").fill("");
  await page.locator(".table-body").focus();
  await page.keyboard.press("PageDown");
  expect(await selected(page)).toBe(1);
});
