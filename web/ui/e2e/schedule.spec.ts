import { expect, test } from "@playwright/test";
import type { TransferScheduleStatus } from "../src/lib/live/protocol";
import { signIn } from "./auth";
import { call } from "./torrents";

test("sets an entire block of the weekly grid with one mode assignment", async ({ page }) => {
  await signIn(page, "/settings/schedule");
  const original = await call(page, "GET", "transfer-schedule") as TransferScheduleStatus;
  try {
    const grid = page.locator(".transfer-week");
    const first = grid.getByRole("button", { name: /^Monday 09:00/ });
    const last = grid.getByRole("button", { name: /^Friday 16:00/ });
    await expect(first).toBeVisible();
    await last.scrollIntoViewIfNeeded();
    const from = await first.boundingBox();
    const to = await last.boundingBox();
    if (!from || !to) throw new Error("Schedule cells were not laid out");
    await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
    await page.mouse.down();
    await page.mouse.move(to.x + to.width / 2, to.y + to.height / 2, { steps: 12 });
    await page.mouse.up();
    await expect(page.getByText("5 selected days · 09:00–17:00")).toBeVisible();
    await page.getByRole("combobox", { name: "Transfer mode" }).selectOption("seed");
    await page.getByRole("button", { name: "Apply mode to range" }).click();
    await expect(grid.locator('[data-mode="seed"]')).toHaveCount(40);
    await expect(grid.getByRole("button", { name: /^Friday 17:00/ })).toHaveAttribute("data-mode", "legacy");
    await page.getByRole("button", { name: "Save transfer schedule" }).click();
    await expect(page.getByText("Transfer schedule saved.")).toBeVisible();
    await page.reload();
    await expect(grid.locator('[data-mode="seed"]')).toHaveCount(40);
  } finally {
    await call(page, "PUT", "transfer-schedule", original.schedule);
  }
});
