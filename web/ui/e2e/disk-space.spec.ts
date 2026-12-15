import { expect, test } from "@playwright/test";
import { mkdirSync } from "node:fs";
import { downloads } from "../playwright.config";
import type { DiskSpaceView } from "../src/lib/live/protocol";
import { signIn } from "./auth";
import { call } from "./torrents";

test("persists a low-space warning by filesystem and clears it when disabled", async ({ page }) => {
  const child = `${downloads}/disk-check`;
  mkdirSync(child, { recursive: true });
  await signIn(page, "/settings/disk-space");
  const read = () => call<DiskSpaceView>(page, "GET", "disk-space");
  const previous = (await read()).settings;
  const banner = page.locator(".disk-space-banner");
  try {
    await page.getByLabel("Enable low disk space warnings").check();
    await page.getByLabel("Minimum free space (%)", { exact: true }).fill("0");
    await page.getByLabel("Minimum free space (GiB)", { exact: true }).fill("1000000");
    await page.getByLabel("Additional folders (one per line)").fill(child);
    await page.getByRole("button", { name: "Save disk space settings" }).click();
    await expect(page.getByText("Disk space settings saved.")).toBeVisible();
    await expect.poll(async () => (await read()).volumes.some((v) => v.status === "low" && v.paths.includes(downloads) && v.paths.includes(child))).toBe(true);
    await expect(banner).toContainText("Low disk space", { timeout: 12_000 });
    await page.reload();
    await expect(banner).toContainText("Low disk space");
    await expect(page.getByLabel("Minimum free space (GiB)", { exact: true })).toHaveValue("1000000");
    await page.getByLabel("Enable low disk space warnings").uncheck();
    await page.getByRole("button", { name: "Save disk space settings" }).click();
    await expect(banner).toHaveCount(0);
  } finally {
    await call(page, "PUT", "disk-space", previous);
  }
});
