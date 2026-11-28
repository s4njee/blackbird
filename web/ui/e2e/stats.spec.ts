import { expect, test } from "@playwright/test";
import { serious } from "./axe";
import { signIn } from "./auth";

test("statistics display one hour of throughput with an accessible readout", async ({ page }) => {
  const points = Array.from({ length: 3600 }, (_, i) => ({
    ts: 1795900000 + i,
    down: Math.round((14 + 11 * Math.sin(i / 300) + 2 * Math.sin(i / 21)) * 1024 ** 2),
    up: Math.round((5 + 3 * Math.cos(i / 210) + Math.sin(i / 17)) * 1024 ** 2),
  }));
  await page.routeWebSocket("**/api/live", (client) => {
    const server = client.connectToServer();
    let firstGlobal = true;
    server.onMessage((message) => {
      const frame = typeof message === "string" ? JSON.parse(message) : null;
      if (frame?.t === "history") {
        client.send(JSON.stringify({ t: "history", points }));
      } else if (frame?.t === "global") {
        if (firstGlobal) client.send(JSON.stringify({ ...frame, point: points.at(-1) }));
        firstGlobal = false;
      } else {
        client.send(message);
      }
    });
  });
  await signIn(page, "/");
  await page.getByRole("link", { name: "Statistics" }).click();
  await expect(page.getByRole("heading", { name: "Statistics" })).toBeVisible();
  await expect(page.locator(".stats-card")).toHaveCount(5);
  await expect(page.locator(".stats-peak")).toHaveText(/Peak [\d.]+ MiB\/s/);
  const chart = page.getByRole("group", { name: "Explore throughput by second" });
  await chart.hover({ position: { x: 150, y: 50 } });
  await expect(chart.getByRole("status")).toHaveText(/\d\d:\d\d:\d\d.*▼.*▲/);
  await chart.focus();
  await page.keyboard.press("End");
  await expect(chart.getByRole("status")).toContainText("▼");
  await page.keyboard.press("Tab");
  await page.mouse.move(0, 0);
  await expect(page.locator(".stats-throughput")).toHaveScreenshot("throughput.png", { maxDiffPixelRatio: 0.01 });
  expect(await serious(page, ".stats-dashboard")).toEqual([]);
});
