import { expect, test, type Page } from "@playwright/test";
import fs from "node:fs";
import { sessions } from "../playwright.config";
import { signIn } from "./auth";
import { serious } from "./axe";
import { ready, rows } from "./table";
import { cleanUp, torrentFile, upload } from "./torrents";

const detail = (page: Page) => page.locator(".detail");
const value = (page: Page, key: string) => detail(page).locator(".general-row").filter({ has: page.getByText(key, { exact: true }) }).locator(".general-value");

test("the General tab shows the torrent and its .torrent details (E30.1)", async ({ page, context }) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  const name = "e2e-general";
  const { data, hash } = torrentFile(name, 40_000, { comment: "Made for the General tab", "created by": "e2e 1.0", "creation date": 1795000000 });
  await signIn(page, "/");
  await ready(page);

  // A mock torrent: General is the first tab and the default; no session copy, so details are unknown.
  await rows(page).first().click();
  await expect(detail(page).getByRole("tab", { name: "General" })).toHaveAttribute("aria-selected", "true");
  await expect(value(page, "Downloaded")).toHaveText(/ of [\d.]+ [KMGT]?i?B$/);
  await expect(value(page, "Pieces")).toHaveText(/^[\d,]+ × [\d.]+ [KMG]iB$/);
  await expect(value(page, "Comment")).toHaveText("Unknown");
  await expect(value(page, "Hash")).toHaveText(/^[0-9a-f]{40}$/);
  expect(await serious(page, ".detail")).toEqual([]);

  // A torrent whose session copy the server can read: rtorrent writes <session>/<HASH>.torrent.
  await upload(page, name, data);
  fs.writeFileSync(`${sessions}/${hash}.torrent`, data);
  try {
    await page.getByPlaceholder("Filter torrents…").fill(name);
    await expect(rows(page)).toHaveCount(1);
    await rows(page).first().click();
    await expect(value(page, "Comment")).toHaveText("Made for the General tab");
    await expect(value(page, "Created by")).toHaveText("e2e 1.0");
    await expect(value(page, "Hash")).toHaveText(hash.toLowerCase());
    await expect(value(page, "Total size")).toHaveText("39.1 KiB");
    await detail(page).locator(".general-row").filter({ has: page.getByText("Comment", { exact: true }) }).hover();
    await detail(page).getByRole("button", { name: "Copy comment" }).click();
    expect(await page.evaluate(() => navigator.clipboard.readText())).toBe("Made for the General tab");
  } finally {
    await cleanUp(page, [hash]);
    fs.rmSync(`${sessions}/${hash}.torrent`, { force: true });
  }
});
