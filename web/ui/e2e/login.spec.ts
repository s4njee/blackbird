import { expect, test } from "@playwright/test";
import { account, signIn } from "./auth";

test("sends signed-out visitors to the login page and back", async ({ page }) => {
  await signIn(page, "/stats");
  await expect(page.getByRole("heading", { name: "Statistics" })).toBeVisible();

  // The session survives a reload.
  await page.reload();
  await expect(page.getByRole("heading", { name: "Statistics" })).toBeVisible();
});

test("shows a wrong password inline", async ({ page }) => {
  await page.goto("/login");
  const card = page.locator(".login-card");
  await expect(card).toBeVisible();
  expect((await card.boundingBox())?.width).toBe(360);
  await expect(page.getByRole("heading", { name: "Sign in" })).toBeVisible();

  await page.getByLabel("User name").fill(account.username);
  await page.getByLabel("Password").fill("not-the-password");
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByRole("alert")).toHaveText("wrong user name or password");
  await expect(page).toHaveURL("/login");
});

test("refuses API calls without a session or CSRF token", async ({ page, request }) => {
  expect((await request.get("/api/v1/session")).status()).toBe(401);

  await signIn(page);
  // The browser's cookie alone is not enough for a mutation.
  const status = await page.evaluate(async () => (await fetch("/api/v1/password", { method: "POST", body: "{}" })).status);
  expect(status).toBe(403);
});
