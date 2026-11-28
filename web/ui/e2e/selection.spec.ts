import { expect, test } from "@playwright/test";
import { signIn } from "./auth";
import { ready, rows, selected, sortBy, sortByName } from "./table";

test("click, ctrl-click, shift-click, checkbox, select all and keyboard", async ({ page }) => {
  await signIn(page, "/");
  await ready(page);
  await sortByName(page);
  const name = async (i: number) => (await rows(page).nth(i).locator(".cell-name").textContent())!;

  await rows(page).nth(1).click();
  expect(await selected(page)).toBe(1);
  await expect(page.locator(".detail-name")).toHaveText(await name(1));
  await rows(page).nth(4).click({ modifiers: ["Shift"] });
  expect(await selected(page)).toBe(4);
  await rows(page).nth(2).click({ modifiers: ["Control"] });
  expect(await selected(page)).toBe(3);
  await expect(rows(page).nth(2)).toHaveAttribute("aria-selected", "false");
  // The most recently clicked row is the detail panel's.
  await expect(page.locator(".detail-name")).toHaveText(await name(2));
  await rows(page).nth(6).locator("input[type=checkbox]").click();
  expect(await selected(page)).toBe(4);

  // Held by hash: a re-sort keeps it.
  await sortBy(page, "Size");
  expect(await selected(page)).toBe(4);

  await page.locator(".table-body").focus();
  await page.keyboard.press("Escape");
  expect(await selected(page)).toBe(0);
  await page.keyboard.press("Control+a");
  expect(await selected(page)).toBe(300);
  await page.keyboard.press("Escape");
  await page.keyboard.press("Home");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Shift+ArrowDown");
  expect(await selected(page)).toBe(2);
  await expect(rows(page).nth(1)).toHaveClass(/row-selected/);
  await page.keyboard.press("End");
  expect(await page.locator(".table-body").evaluate((el) => el.scrollTop)).toBeGreaterThan(0);
});
