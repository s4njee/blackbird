import { expect, test } from "@playwright/test";
import { signIn } from "./auth";

const box = async (page: import("@playwright/test").Page, selector: string) => (await page.locator(selector).first().boundingBox())!;

test("frame 1a regions at 1600px, and the responsive rules", async ({ page }) => {
  await signIn(page, "/");
  await expect(page.locator(".row").first()).toBeVisible();
  expect((await box(page, ".topbar")).height).toBe(44);
  expect((await box(page, ".toolbar")).height).toBe(36);
  expect((await box(page, ".sidebar")).width).toBe(196);
  expect((await box(page, ".table-header")).height).toBe(28);
  expect((await box(page, ".row")).height).toBe(30);
  expect((await box(page, ".detail-frame")).height).toBe(288);
  expect((await box(page, ".statusbar")).height).toBe(26);

  for (const width of [1280, 1000, 880]) {
    await page.setViewportSize({ width, height: 800 });
    await page.waitForTimeout(100);
    const sidebar = await page.locator(".workspace > .sidebar").isVisible();
    const dropdown = await page.locator(".toolbar .status-select").isVisible();
    expect(sidebar).toBe(width >= 1100);
    expect(dropdown).toBe(width < 1100);
    const headers = await page.locator(".header-label").allTextContents();
    expect(headers.includes("Tracker")).toBe(width >= 900);
  }
  // No horizontal page scroll at the narrowest width.
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
});

test("the detail panel resizes and collapses, the sidebar collapses, and both persist", async ({ page }) => {
  await signIn(page, "/");
  const splitter = page.getByRole("separator", { name: "Resize the details" });
  await splitter.focus();
  await page.keyboard.press("ArrowUp");
  await expect(page.locator(".detail-frame")).toHaveCSS("height", "304px");
  await page.locator(".table-body").focus();
  await page.keyboard.press("Control+j");
  await expect(page.locator(".detail-frame")).toHaveCount(0);
  await page.keyboard.press("Control+b");
  await expect(page.locator(".workspace > .sidebar")).toHaveCount(0);
  await page.waitForTimeout(700); // preferences save after 500 ms
  await page.reload();
  await expect(page.locator(".row").first()).toBeVisible();
  await expect(page.locator(".detail-frame")).toHaveCount(0);
  await expect(page.locator(".workspace > .sidebar")).toHaveCount(0);
  await page.keyboard.press("Control+j");
  await page.keyboard.press("Control+b");
  await expect(page.locator(".detail-frame")).toHaveCSS("height", "304px");
  await page.waitForTimeout(700);
});

test("the main window has no serious accessibility violations", async ({ page }) => {
  const { default: AxeBuilder } = await import("@axe-core/playwright");
  await signIn(page, "/");
  await expect(page.locator(".row").first()).toBeVisible();
  await page.locator(".row").nth(2).click();
  const results = await new AxeBuilder({ page }).analyze();
  const serious = results.violations
    .filter((v) => v.impact === "serious" || v.impact === "critical")
    .map((v) => `${v.id}: ${v.help} (${v.nodes.slice(0, 3).map((n) => n.target.join(" ")).join(", ")})`);
  expect(serious).toEqual([]);
});
