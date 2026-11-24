import { expect, test } from "@playwright/test";

test("serves the embedded console and supports direct entry and navigation", async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(error.message));

  await page.goto("/settings/general");
  await expect(page.getByRole("heading", { name: "Settings" })).toBeVisible();
  await page.getByRole("link", { name: "rTorrent" }).click();
  await expect(page).toHaveURL("/");
  await expect(page.getByRole("heading", { name: "Torrents" })).toBeVisible();
  await page.getByRole("button", { name: "Check server" }).click();
  await expect(page.getByRole("status")).toHaveText("Server is reachable.");
  expect(errors).toEqual([]);
});
