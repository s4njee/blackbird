import { expect, test } from "@playwright/test";
import { signIn } from "./auth";

test("serves the embedded console and supports direct entry and navigation", async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(error.message));
  // The strict CSP (E15.1) reports blocked inline script or style as console errors.
  page.on("console", (message) => {
    // The signed-out session check answers 401 by design; browsers log it.
    if (message.type() === "error" && !message.text().includes("status of 401")) errors.push(message.text());
  });

  await signIn(page, "/settings/general");
  await expect(page.getByRole("heading", { name: "Settings" })).toBeVisible();
  await page.getByRole("link", { name: "rTorrent" }).click();
  await expect(page).toHaveURL("/");
  await expect(page.getByRole("heading", { name: "Torrents" })).toBeVisible();
  await page.getByRole("button", { name: "Check server" }).click();
  await expect(page.getByRole("status")).toHaveText("Server is reachable.");
  expect(errors).toEqual([]);
});

test("sends the security headers with the console", async ({ request }) => {
  const response = await request.get("/");
  const headers = response.headers();
  expect(headers["content-security-policy"]).toContain("script-src 'self'");
  expect(headers["content-security-policy"]).not.toContain("unsafe-inline");
  expect(headers["x-content-type-options"]).toBe("nosniff");
  expect(headers["referrer-policy"]).toBe("no-referrer");
  expect(await response.text()).toContain('<meta name="rstorrent-base" content="/">');
});
