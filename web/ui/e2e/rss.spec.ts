import { createServer } from "node:http";
import { expect, test } from "@playwright/test";
import type { RSSView } from "../src/lib/live/protocol";
import { signIn } from "./auth";
import { call, cleanUp, torrentFile } from "./torrents";

test("previews an RSS rule, skips the back catalog, and imports a new match", async ({ page }) => {
  const torrent = torrentFile("RSS Fixture Episode");
  let published = false;
  let attachmentRequests = 0;
  const feed = createServer((req, res) => {
    if (req.url === "/episode.torrent") {
      attachmentRequests++;
      res.setHeader("Content-Type", "application/x-bittorrent");
      res.end(torrent.data);
      return;
    }
    const old = `<item><guid>old</guid><title>Fixture Episode back catalog</title><enclosure url="/episode.torrent" type="application/x-bittorrent"/></item>`;
    const fresh = `<item><guid>new</guid><title>Fixture Episode new release</title><enclosure url="/episode.torrent" type="application/x-bittorrent"/></item>`;
    res.setHeader("Content-Type", "application/rss+xml");
    res.end(`<rss><channel>${published ? fresh : ""}${old}</channel></rss>`);
  });
  await new Promise<void>((resolve) => feed.listen(0, "127.0.0.1", resolve));
  const address = feed.address();
  if (!address || typeof address === "string") throw new Error("RSS fixture did not start");
  try {
    await signIn(page, "/settings/rss");
    await page.getByRole("button", { name: "Add subscription" }).click();
    await page.getByLabel("Feed name").fill("Local episode feed");
    await page.getByLabel("Feed URL").fill(`http://127.0.0.1:${address.port}/feed`);
    await page.getByRole("button", { name: "Add rule", exact: true }).click();
    await page.getByLabel("Rule name").fill("Episodes");
    await page.getByLabel("Include", { exact: true }).fill("fixture episode");
    await page.getByRole("button", { name: "Preview matches" }).click();
    await expect(page.getByText("Fixture Episode back catalog · Matches Episodes")).toBeVisible();
    expect(attachmentRequests).toBe(0);
    await page.getByLabel("Enable automatic downloads").check();
    await page.getByRole("button", { name: "Save RSS subscriptions" }).click();
    await expect(page.getByText("RSS subscriptions saved.")).toBeVisible();
    const view = () => call<RSSView>(page, "GET", "rss");
    await expect.poll(async () => (await view()).statuses[0]?.initialized).toBe(true);
    expect(attachmentRequests).toBe(0);
    published = true;
    // The server throttles manual checks for ten seconds after any check.
    await expect.poll(async () => Date.now() - Date.parse((await view()).statuses[0]?.checked ?? ""), { timeout: 15_000 }).toBeGreaterThan(10_000);
    await page.getByRole("button", { name: "Check saved feed now" }).click();
    await expect(page.getByText("Check scheduled with the saved rules.")).toBeVisible();
    await expect.poll(async () => (await view()).history[0]?.status).toBe("added");
    await page.reload();
    await expect(page.getByLabel("Feed name")).toHaveValue("Local episode feed");
    await expect(page.getByText(/added · Fixture Episode new release/)).toBeVisible();
    expect(attachmentRequests).toBe(1);
  } finally {
    feed.close();
    await call(page, "PUT", "rss", { feeds: [] });
    await cleanUp(page, [torrent.hash]);
  }
});
