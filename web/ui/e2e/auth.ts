import { expect, type Page } from "@playwright/test";

/** The account playwright.config.ts creates before starting the server. */
export const account = { username: "e2e", password: "e2e-password" };

export async function signIn(page: Page, path = "/") {
  await page.goto(path);
  await expect(page).toHaveURL(/\/login\?next=/);
  await page.getByLabel("User name").fill(account.username);
  await page.getByLabel("Password").fill(account.password);
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page).toHaveURL(path);
}
