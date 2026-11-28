import { expect, test, type Page } from "@playwright/test";
import { signIn } from "./auth";
import { ready } from "./table";

const columns = ["hash", "name", "size", "completed", "status", "seeds", "peers", "down", "up", "eta", "ratio", "label", "added", "tracker", "directory", "message", "uploaded", "finished", "queue", "priority"];

/** Replaces the live socket: none at all (loading), or an empty session. */
async function stubLive(page: Page, mode: "silent" | "empty") {
  await page.routeWebSocket(/\/api\/live$/, (ws) => {
    if (mode === "silent") return;
    ws.send(JSON.stringify({ t: "hello", version: 0, serverVersion: "test", epoch: "e", daemon: { version: "0.15.7", libtorrent: "0.15.7", rpc: "json" }, columns, user: { name: "e2e", role: "admin" } }));
    ws.send(JSON.stringify({ t: "snapshot", epoch: "e", seq: 0, ids: [], cols: columns.map(() => []), dict: { labels: [], trackers: [], directories: [], messages: [] } }));
  });
}

test("top bar matches its baseline", async ({ page }) => {
  await signIn(page, "/");
  await ready(page);
  // Live numbers are masked; layout, type and colour are compared.
  await expect(page.locator(".topbar")).toHaveScreenshot("topbar.png", { mask: [page.locator(".rates"), page.locator(".sparkline")], maxDiffPixelRatio: 0.01 });
});

test("loading, empty and no-match states", async ({ page }) => {
  await stubLive(page, "silent");
  await signIn(page, "/");
  await expect(page.getByLabel("Loading torrents")).toBeVisible();
  await expect(page.locator(".shimmer-row")).toHaveCount(8);
  await expect(page.locator(".table")).toHaveScreenshot("loading.png", { animations: "disabled", maxDiffPixelRatio: 0.01 });
});

test("an empty session offers to add torrents", async ({ page }) => {
  await stubLive(page, "empty");
  await signIn(page, "/");
  await expect(page.getByText("No torrents yet")).toBeVisible();
  await expect(page.getByRole("button", { name: "Add torrent" }).last()).toBeVisible();
  await expect(page.locator(".table")).toHaveScreenshot("empty.png", { maxDiffPixelRatio: 0.01 });
});

test("a filter that matches nothing can be cleared", async ({ page }) => {
  await signIn(page, "/");
  await ready(page);
  await page.getByPlaceholder("Filter torrents…").fill("no-such-torrent-anywhere");
  await expect(page.getByText("No torrents match this filter")).toBeVisible();
  await page.getByRole("button", { name: "Clear filters" }).click();
  await ready(page);
  await expect(page.getByText("No torrents match this filter")).toBeHidden();
});
