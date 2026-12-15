import { expect, test } from "@playwright/test";
import type { WatchFolders } from "../src/lib/live/protocol";
import { signIn } from "./auth";
import { call } from "./torrents";

test("filters operator events and previews a redacted diagnostics report", async ({ page }) => {
  await signIn(page, "/settings/system-log");
  const watched = await call<WatchFolders>(page, "GET", "watch-folders");
  await call(page, "PUT", "watch-folders", watched);
  await expect(page.getByRole("heading", { name: "System Log" })).toBeVisible();
  await page.getByRole("combobox", { name: "Source" }).selectOption("audit");
  await page.getByRole("textbox", { name: "Search log" }).fill("watch-folders");
  const log = page.getByRole("table", { name: "System log entries" });
  await expect(log).toContainText("audit · watch-folders");
  await page.reload();
  await expect(log).toContainText("audit · watch-folders");

  await page.getByRole("link", { name: "Diagnostics" }).click();
  await expect(page.getByRole("heading", { name: "RPC connection" })).toBeVisible();
  await expect(page.locator(".support-check").getByText("rTorrent responds over RPC.", { exact: false })).toBeVisible();
  await expect(page.getByRole("button", { name: "Run external port check" })).toHaveCount(0);
  await page.getByText("Preview redacted report").click();
  const preview = page.locator(".support-report pre");
  await expect(preview).toContainText("Blackbird Diagnostics — redacted");
  await expect(preview).not.toContainText(/e2e\/\.state|127\.0\.0\.1|scgi:\/\//);
});
