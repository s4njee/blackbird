import { expect, test, type Page } from "@playwright/test";
import { frozenAt } from "../../playwright.docs.config";

// Each scene is a screenshot a guide page shows as ![…](/shots/<scene>.png).
// docs-site's build fails when a page names a scene that isn't here.

async function signIn(page: Page, to = "/") {
  await page.clock.setFixedTime(new Date(frozenAt * 1000));
  await page.goto(to);
  await page.getByLabel("User name").fill("alex");
  await page.getByLabel("Password").fill("docs-password");
  await page.getByRole("button", { name: "Sign in" }).click();
  await page.waitForURL((url) => !url.pathname.startsWith("/login"));
  // Each scene starts from default preferences (a filter chosen in one would carry over).
  await page.evaluate(async () => {
    const session = await (await fetch("/api/v1/session")).json();
    await fetch("/api/v1/prefs", { method: "PUT", headers: { "Content-Type": "application/json", "X-CSRF-Token": session.csrfToken }, body: "{}" });
  });
  await page.goto(to);
}

async function listReady(page: Page) {
  await expect(page.locator(".row:not([hidden])").first()).toBeVisible();
  // Sort by name so the order doesn't depend on rates.
  await page.getByRole("columnheader", { name: "Name", exact: true }).getByRole("button").click();
}

// The parts drawn from the server's own clock: the top bar's rate history. With rates
// frozen it would be two flat lines whose length depends on how long the server has run.
// Transitions are off too, so a control isn't caught between two colours.
const unsteady = ".sparkline polyline { visibility: hidden; } *, *::before, *::after { transition: none !important; }";

async function shot(page: Page, scene: string) {
  await page.addStyleTag({ content: unsteady });
  await page.mouse.move(0, 0);
  // Let live updates and transitions settle, and every image finish decoding (Chromium
  // otherwise sometimes draws the scaled logo at a lower resampling quality).
  await page.evaluate(() => Promise.all(Array.from(document.images, (image) => image.decode().catch(() => undefined))));
  await page.waitForTimeout(1500);
  await expect(page).toHaveScreenshot(`${scene}.png`);
}

// The server smooths download rates over a few polls, so ETAs settle in the first
// half-minute; wait for them before the first scene.
test.beforeAll(async ({ browser }) => {
  test.setTimeout(120_000);
  const page = await browser.newPage();
  await signIn(page);
  await listReady(page);
  const table = page.locator(".row:not([hidden])");
  let last = "", same = 0;
  for (let i = 0; i < 100 && same < 5; i++) {
    const text = (await table.allTextContents()).join("\n");
    same = text === last ? same + 1 : 0;
    last = text;
    await page.waitForTimeout(1000);
  }
  await page.close();
});

test("sign-in", async ({ page }) => {
  await page.clock.setFixedTime(new Date(frozenAt * 1000));
  await page.goto("/login");
  await expect(page.getByRole("button", { name: "Sign in" })).toBeVisible();
  await shot(page, "sign-in");
});

test("torrent list", async ({ page }) => {
  await signIn(page);
  await listReady(page);
  await shot(page, "torrent-list");
});

test("a label filter", async ({ page }) => {
  await signIn(page);
  await listReady(page);
  await page.getByRole("list", { name: "Labels" }).getByRole("button", { name: /^Media / }).click();
  await shot(page, "filter-label");
});

test("the detail panel", async ({ page }) => {
  await signIn(page);
  await listReady(page);
  await page.locator(".row:not([hidden])").nth(2).click();
  await expect(page.locator(".detail")).toBeVisible();
  await shot(page, "detail-general");
  await page.locator(".detail").getByRole("tab", { name: "Files", exact: true }).click();
  await shot(page, "detail-files");
});

test("the Why? tab", async ({ page }) => {
  await signIn(page);
  await listReady(page);
  await page.getByRole("list", { name: "Status" }).getByRole("button", { name: /^Error [\d,]+$/ }).click();
  await page.locator(".row:not([hidden])").first().click();
  await page.locator(".detail").getByRole("tab", { name: "Why?", exact: true }).click();
  await expect(page.locator(".detail").getByRole("list", { name: /Why isn't it/ })).toBeVisible();
  await shot(page, "detail-why");
});

test("adding a torrent", async ({ page }) => {
  await signIn(page);
  await listReady(page);
  await page.getByRole("button", { name: "Add torrent" }).first().click();
  await expect(page.getByRole("dialog", { name: "Add torrent" })).toBeVisible();
  await shot(page, "add-dialog");
});

test("settings", async ({ page }) => {
  await signIn(page, "/settings/bandwidth");
  await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
  await shot(page, "settings-bandwidth");
});

test("statistics", async ({ page }) => {
  await signIn(page, "/stats");
  await expect(page.getByRole("heading", { name: "Statistics" })).toBeVisible();
  // The throughput chart plots the server's clock, and the disk card and volumes show this
  // machine's disks; the rest comes from the frozen torrents.
  await page.addStyleTag({
    content: ".stats-throughput, .stats-card:has(dt:is(:only-child, :first-child)):nth-child(5), .stats-panel:has(#volume-heading) { display: none; }",
  });
  await shot(page, "statistics");
});
