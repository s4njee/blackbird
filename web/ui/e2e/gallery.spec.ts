import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";

async function serious(page: Page) {
  const results = await new AxeBuilder({ page }).analyze();
  return results.violations
    .filter((v) => v.impact === "serious" || v.impact === "critical")
    .map((v) => `${v.id}: ${v.help} (${v.nodes.map((n) => n.target.join(" ")).join(", ")})`);
}

test("the component gallery has no serious accessibility violations", async ({ page }) => {
  const errors: string[] = [];
  // The signed-out session check answers 401 by design.
  page.on("console", (m) => m.type() === "error" && !m.text().includes("status of 401") && errors.push(m.text()));
  await page.goto("/dev/gallery");
  await expect(page.getByRole("heading", { name: "Components" })).toBeVisible();
  expect(await serious(page)).toEqual([]);

  // Open the menu and its submenu, then the dialog, and check again.
  await page.getByRole("button", { name: "Open menu" }).click();
  const menu = page.getByRole("menu", { name: "Torrent actions" });
  await expect(menu).toBeVisible();
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowRight");
  await expect(page.getByRole("menuitem", { name: "New label…" })).toBeVisible();
  expect(await serious(page)).toEqual([]);
  await page.keyboard.press("Escape");
  await page.keyboard.press("Escape");
  await expect(menu).toBeHidden();

  await page.getByRole("button", { name: "Open dialog" }).click();
  await expect(page.getByRole("dialog", { name: "Remove 3 torrents?" })).toBeVisible();
  expect(await serious(page)).toEqual([]);
  await page.keyboard.press("Escape");
  await expect(page.getByRole("button", { name: "Open dialog" })).toBeFocused();
  expect(errors).toEqual([]);
});
