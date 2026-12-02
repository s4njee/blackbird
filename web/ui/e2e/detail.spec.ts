import { expect, test, type Page } from "@playwright/test";
import { signIn } from "./auth";
import { serious } from "./axe";
import { ready, rows } from "./table";
import { cleanUp, multiFileTorrent, upload } from "./torrents";

const detail = (page: Page) => page.locator(".detail");
const fact = (page: Page, key: string) => detail(page).locator(".fact").filter({ has: page.getByText(key, { exact: true }) }).locator("dd");
const tab = (page: Page, name: string) => detail(page).getByRole("tab", { name });

/** Focus the first downloading torrent (the mock gives those peers and rates). */
async function focusDownloading(page: Page) {
  await page.getByRole("button", { name: /^Downloading/ }).click();
  await rows(page).first().click();
  return (await rows(page).first().locator(".cell-name").textContent())!;
}

test("shell: facts, copy, cached tabs, polling and the saved tab (E20.1)", async ({ page, context }) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  const focusFrames: string[] = [];
  page.on("websocket", (ws) => ws.on("framesent", (f) => typeof f.payload === "string" && f.payload.includes('"t":"focus"') && focusFrames.push(f.payload)));
  await signIn(page, "/");
  await ready(page);
  await expect(detail(page).getByText("Select a torrent")).toBeVisible();

  const name = await focusDownloading(page);
  await expect(detail(page).locator(".detail-name")).toHaveText(name);
  await expect(fact(page, "Hash")).toHaveText(/^[0-9a-f]{40}$/);
  await expect(fact(page, "Pieces")).toHaveText(/^[\d,]+ × [\d.]+ [KMG]iB$/);
  await expect(fact(page, "Private")).toHaveText(/^(Yes|No)$/);
  await expect(fact(page, "Down rate")).toHaveClass(/fact-down/);
  const hash = (await fact(page, "Hash").textContent())!;
  await detail(page).locator(".facts").getByRole("button", { name: "Copy info hash" }).click();
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(hash);

  // Only the open tab is polled; a tab seen before shows at once.
  await tab(page, "Peers").click();
  await expect(detail(page).getByRole("grid", { name: "Peers" })).toBeVisible();
  await expect.poll(() => focusFrames.at(-1)).toContain('"tab":"peers"');
  await tab(page, "Files").click();
  await expect(detail(page).getByRole("treegrid", { name: "Files" })).toBeVisible();
  await tab(page, "Peers").click();
  await expect(detail(page).getByRole("grid", { name: "Peers" })).toBeVisible({ timeout: 100 });
  expect(await serious(page, ".detail")).toEqual([]);

  // The last tab comes back after a reload.
  const saved = page.waitForResponse((r) => r.url().endsWith("/api/v1/prefs") && r.request().method() === "PATCH");
  await tab(page, "Trackers").click();
  await saved;
  await page.reload();
  await ready(page);
  await rows(page).first().click();
  await expect(tab(page, "Trackers")).toHaveAttribute("aria-selected", "true");
  await expect(detail(page).getByRole("listbox", { name: "Trackers" })).toBeVisible();
});

test("files: a 10k-file tree, folder and keyboard priorities, smooth scrolling (E20.2)", async ({ page }) => {
  const name = "e2e-detail-10k-files";
  const { data, hash } = multiFileTorrent(name, 10_000);
  await signIn(page, "/");
  await upload(page, name, data);
  try {
    await page.getByPlaceholder("Filter torrents…").fill(name);
    await expect(rows(page)).toHaveCount(1);
    await rows(page).first().click();
    await tab(page, "Files").click();
    const files = detail(page).getByRole("treegrid", { name: "Files" });
    await expect(files).toHaveAttribute("aria-rowcount", "10021");
    const folder = files.getByRole("row", { name: /folder00/ }).first();
    await expect(folder).toHaveAttribute("aria-expanded", "true");
    await expect(folder.locator(".cell-right").first()).toHaveText(/KiB$/);

    // Collapsing a folder hides its 500 files.
    await folder.getByRole("button", { name: "Collapse" }).click();
    await expect(files).toHaveAttribute("aria-rowcount", "9521");
    await expect(folder).toHaveAttribute("aria-expanded", "false");

    // "Set all" on a folder sets every file in it, and sticks once polled.
    await folder.getByRole("button", { name: "Set all" }).click();
    await page.getByRole("menuitem", { name: /Priority: Skip/ }).click();
    await expect(folder).toHaveClass(/file-skip/);
    await page.waitForTimeout(3000);
    await expect(folder).toHaveClass(/file-skip/);

    // Keyboard: arrows move, Right opens, H sets High.
    await folder.getByRole("button", { name: "Expand" }).click();
    const first = files.getByRole("row", { name: /file00000\.bin/ });
    await expect(first.locator(".priority-chip")).toHaveText("Skip");
    await files.focus();
    await page.keyboard.press("ArrowDown");
    await page.keyboard.press("h");
    await expect(first.locator(".priority-chip")).toHaveText("High");
    // Mixed priorities: the folder is no longer dimmed as skipped.
    await expect(folder).not.toHaveClass(/file-skip/);

    // Smooth: scroll the whole list a step per frame.
    const frames = await files.evaluate(async (el) => {
      const gaps: number[] = [];
      let last = performance.now();
      while (el.scrollTop + el.clientHeight < el.scrollHeight - 1) {
        el.scrollTop += 2000;
        await new Promise(requestAnimationFrame);
        const now = performance.now();
        gaps.push(now - last);
        last = now;
      }
      gaps.sort((a, b) => a - b);
      return { p95: gaps[Math.floor(gaps.length * 0.95)], count: gaps.length };
    });
    console.log(`10k files: ${frames.count} frames, p95 ${frames.p95.toFixed(1)} ms between frames`);
    expect(frames.p95).toBeLessThan(34);
    await expect(files.getByRole("row", { name: /file09999\.bin/ })).toBeVisible();
  } finally {
    await cleanUp(page, [hash]);
  }
});

test("peers: header, sorting, flag legend, copy, disconnect and ban (E20.3)", async ({ page, context }) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  await signIn(page, "/");
  await ready(page);
  await focusDownloading(page);
  await tab(page, "Peers").click();
  const grid = detail(page).getByRole("grid", { name: "Peers" });
  await expect(detail(page).getByRole("heading", { name: /^Peers — \d+ connected$/ })).toBeVisible();
  await grid.getByRole("button", { name: "IP" }).click();
  await expect(grid.getByRole("columnheader", { name: /IP/ })).toHaveAttribute("aria-sort", "ascending");
  const ips = await grid.locator(".detail-row > span:first-child").allTextContents();
  const key = (ip: string) => ip.split(".").map((n) => n.padStart(3, "0")).join(".");
  expect(ips.map(key)).toEqual([...ips].map(key).sort());

  await grid.getByLabel(/^Flags: E encrypted/).hover();
  await expect(page.getByText("E encrypted · O obfuscated · I incoming · S snubbed · P preferred · U unwanted").first()).toBeVisible();

  const row = grid.getByRole("row").nth(1);
  await row.click({ button: "right" });
  await page.getByRole("menuitem", { name: "Copy address" }).click();
  expect(await page.evaluate(() => navigator.clipboard.readText())).toMatch(/^[\d.]+:\d+$/);
  await row.click({ button: "right" });
  await page.getByRole("menuitem", { name: "Disconnect" }).click();
  await expect(page.locator(".toast").filter({ hasText: /^Disconnected / })).toBeVisible();
  await row.click({ button: "right" });
  await page.getByRole("menuitem", { name: "Ban" }).click();
  await expect(page.locator(".toast").filter({ hasText: /^Banned / })).toBeVisible();
});

test("trackers: status, add, remove disables, enable, reannounce (E20.4)", async ({ page }) => {
  await signIn(page, "/");
  await ready(page);
  await focusDownloading(page);
  await tab(page, "Trackers").click();
  const list = detail(page).getByRole("listbox", { name: "Trackers" });
  await expect(list.getByRole("option", { name: /\[DHT\].*nodes/ })).toBeVisible();
  await expect(list.locator(".tracker-row").first().locator(".tracker-status")).toHaveText(/Working|Timed out|Failed|Not contacted yet/);
  const remove = detail(page).getByRole("button", { name: "Remove" });
  await expect(remove).toBeDisabled();

  const url = "udp://tracker.e2e-detail.example:1337/announce";
  await detail(page).getByRole("button", { name: "Add tracker" }).click();
  const dialog = page.getByRole("dialog", { name: "Add trackers" });
  await dialog.getByLabel("Announce URLs — one per line").fill("ftp://nope.example/x");
  await expect(dialog.getByText("Line 1: needs an http, https or udp URL")).toBeVisible();
  await dialog.getByLabel("Announce URLs — one per line").fill(url);
  await dialog.getByRole("button", { name: "Add" }).click();
  await expect(page.locator(".toast").filter({ hasText: "Tracker added" })).toBeVisible();
  const added = list.getByRole("option", { name: new RegExp(url.replace(/[.]/g, "\\.")) });
  await expect(added).toBeVisible();

  await added.click();
  await expect(remove).toBeEnabled();
  await remove.click();
  await expect(page.locator(".toast").filter({ hasText: "Tracker disabled" })).toBeVisible();
  await expect(added.locator(".tracker-status")).toHaveText("Disabled");
  await added.click({ button: "right" });
  await page.getByRole("menuitem", { name: "Enable" }).click();
  await expect(added.locator(".tracker-status")).not.toHaveText("Disabled");

  await detail(page).getByRole("button", { name: "Force reannounce" }).click();
  await expect(page.locator(".toast").filter({ hasText: "Reannouncing 1 torrent" })).toBeVisible();
});

test("transfer chart and pieces map (E20.5, E20.6)", async ({ page }) => {
  await signIn(page, "/");
  await ready(page);
  await focusDownloading(page);
  await tab(page, "Transfer").click();
  const chart = detail(page).getByRole("img", { name: /Download and upload over the last 5 minutes/ });
  await expect(chart).toBeVisible();
  await expect(fact(page, "Connections")).toHaveText(/\(max [\d,]+\)$/);
  await expect(fact(page, "Reannounce")).toHaveText(/^(in |now)/);
  const box = (await chart.boundingBox())!;
  await page.mouse.move(box.x + box.width - 3, box.y + box.height / 2);
  await expect(detail(page).locator(".chart-readout")).toHaveText(/^\d\d:\d\d:\d\d ▼ .+ ▲ /);
  await page.mouse.move(0, 0);
  await expect(detail(page).locator(".transfer")).toHaveScreenshot("transfer.png", {
    mask: [detail(page).locator(".chart-svg"), detail(page).locator(".chart-max, .chart-peak"), detail(page).locator(".transfer-facts dd")],
    maxDiffPixelRatio: 0.02,
  });

  await tab(page, "Pieces").click();
  await expect(detail(page).locator(".pieces-caption")).toHaveText(/^[\d,]+ × [\d.]+ [KMG]iB, have [\d,]+$/);
  await expect(detail(page).getByRole("img", { name: /^Piece map: / })).toBeVisible();
  await expect(detail(page).locator(".availability-value")).toHaveText(/^\d+\.\d\d$/);
  await expect(detail(page).locator(".pieces")).toHaveScreenshot("pieces.png", {
    mask: [detail(page).locator(".pieces-map"), detail(page).locator(".pieces-caption"), detail(page).locator(".availability-value"), detail(page).locator(".availability-track")],
    maxDiffPixelRatio: 0.02,
  });
  expect(await serious(page, ".detail")).toEqual([]);
});
