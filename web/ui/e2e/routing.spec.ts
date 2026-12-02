import { expect, test } from "@playwright/test";
import { signIn } from "./auth";

test("filters live in the URL, and the connection and scroll survive route changes", async ({ page }) => {
  await signIn(page, "/?status=seeding");
  await expect(page.getByRole("button", { name: /Seeding/ })).toHaveAttribute("aria-pressed", "true");
  // The readout fills in once the snapshot arrives.
  await expect(page.locator(".toolbar-readout")).toHaveText(/of 300 shown/);
  await expect(page.locator(".toolbar-readout")).not.toHaveText(/300 of 300/);

  await page.getByRole("button", { name: /^Error / }).click();
  await expect(page).toHaveURL(/status=errored/);
  await page.getByPlaceholder("Filter torrents…").fill("iso");
  await expect(page).toHaveURL(/q=iso/);

  await page.getByRole("list", { name: "Status" }).getByRole("button", { name: /^All [\d,]+$/ }).click();
  await page.getByPlaceholder("Filter torrents…").fill("");
  await expect(page).toHaveURL(/\/$/);
  await page.locator(".table-body").evaluate((el) => (el.scrollTop = 900));
  const sockets: string[] = [];
  page.on("websocket", (ws) => sockets.push(ws.url()));
  await page.getByRole("link", { name: "Settings" }).click();
  await expect(page.getByRole("heading", { name: "Settings" })).toBeVisible();
  await page.getByRole("link", { name: "Blackbird" }).click();
  await expect(page.locator(".row").first()).toBeVisible();
  expect(await page.locator(".table-body").evaluate((el) => el.scrollTop)).toBe(900);
  expect(sockets).toEqual([]); // no reconnection
});
