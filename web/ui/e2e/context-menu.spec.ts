import { expect, test } from "@playwright/test";
import { signIn } from "./auth";
import { ready, rows, selected, sortByName } from "./table";

test("right-click keeps or replaces the selection, labels and dismisses", async ({ page }) => {
  await signIn(page, "/");
  await ready(page);
  await sortByName(page);
  await rows(page).nth(0).click();
  await rows(page).nth(2).click({ modifiers: ["Shift"] });
  await rows(page).nth(1).click({ button: "right" });
  const menu = page.getByRole("menu", { name: "Torrent actions" });
  await expect(menu).toBeVisible();
  expect(await selected(page)).toBe(3); // inside the selection: kept
  const items = await menu.getByRole("menuitem").allTextContents();
  expect(items.map((t) => t.replace(/(Space|Del|⇧Del)$/, "").trim())).toEqual([
    "Start", "Pause", "Stop", "Force recheck", "Force reannounce", "Set label", "Tags", "Queue", "Move data…", "Extract now", "Share limits…", "Download", "Copy magnet link", "Remove", "Remove + data",
  ]);
  await expect(menu.getByRole("menuitem", { name: /Remove \+ data/ })).toHaveClass(/menu-item-danger/);
  await page.keyboard.press("Escape");
  await expect(menu).toBeHidden();

  // Outside the selection: replaced.
  await rows(page).nth(5).click({ button: "right" });
  expect(await selected(page)).toBe(1);
  await page.getByRole("menuitem", { name: /Set label/ }).click();
  await page.getByRole("menuitem", { name: "No label" }).waitFor();
  const name = (await rows(page).nth(5).locator(".cell-name").textContent())!;
  await page.getByRole("menuitem", { name: "No label" }).click();
  await expect(menu).toBeHidden();
  await expect(rows(page).filter({ hasText: name }).locator(".chip")).toBeHidden();

  // Scrolling dismisses; it opens at the cursor, inside the viewport.
  await rows(page).nth(3).click({ button: "right", position: { x: 1380, y: 10 } });
  const box = (await menu.boundingBox())!;
  expect(box.x + box.width).toBeLessThanOrEqual(1600);
  await page.waitForTimeout(100);
  await page.locator(".table-body").evaluate((el) => el.scrollBy(0, 60));
  await expect(menu).toBeHidden();
});
