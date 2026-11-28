import { expect, test } from "@playwright/test";
import { signIn } from "./auth";

test("settings validate edits, warn before leaving, and save changed keys", async ({ page }) => {
  await signIn(page, "/settings/connection");
  const listening = page.getByRole("textbox", { name: "Listening port" });
  const save = page.getByRole("button", { name: "Save", exact: true });
  const revert = page.getByRole("button", { name: "Revert", exact: true });
  await expect(listening).not.toHaveValue("");
  const original = await listening.inputValue();
  await expect(save).toBeDisabled();
  await expect(revert).toBeDisabled();
  await listening.fill("65536");
  await expect(page.getByText(/Enter a port from 1 to 65535/)).toBeVisible();
  await expect(save).toBeDisabled();
  await expect(revert).toBeEnabled();

  page.once("dialog", (dialog) => void dialog.dismiss());
  await page.getByRole("link", { name: "rTorrent" }).click();
  await expect(page).toHaveURL(/\/settings\/connection$/);
  await revert.click();
  await expect(listening).toHaveValue(original);

  const next = original === "51515-51515" ? "51516" : "51515";
  await listening.fill(next);
  const patch = page.waitForRequest((request) => request.method() === "PATCH" && request.url().endsWith("/api/v1/settings"));
  await save.click();
  expect((await patch).postDataJSON()).toEqual({ values: { "network.port_range": next } });
  await expect(page.getByRole("list", { name: "Save results" })).toContainText("Listening port · Saved");
  await expect(save).toBeDisabled();
});
