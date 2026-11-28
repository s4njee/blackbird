import { expect, type Page } from "@playwright/test";

/** The account playwright.config.ts creates before starting the server. */
export const account = { username: "e2e", password: "e2e-password" };

/** Each test starts from default preferences (they are per user, and tests share one). */
async function resetPrefs(page: Page) {
  await page.evaluate(async () => {
    const session = await (await fetch("/api/v1/session")).json();
    await fetch("/api/v1/prefs", { method: "PUT", headers: { "Content-Type": "application/json", "X-CSRF-Token": session.csrfToken }, body: "{}" });
  });
}

export async function signIn(page: Page, path = "/") {
  await page.goto(path);
  await expect(page).toHaveURL(/\/login\?next=/);
  await page.getByLabel("User name").fill(account.username);
  await page.getByLabel("Password").fill(account.password);
  await page.getByRole("button", { name: "Sign in" }).click();
  // Saved filters may add a query string until the prefs are reset.
  const pathname = new URL(path, "http://x").pathname;
  await page.waitForURL((url) => url.pathname === pathname);
  await resetPrefs(page);
  await page.goto(path);
  await expect(page).toHaveURL(path);
}
