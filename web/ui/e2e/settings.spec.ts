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

test("bandwidth saves normal and alternative limits in catalogue order", async ({ page }) => {
  await signIn(page, "/settings/bandwidth");
  const normal = page.getByRole("textbox", { name: "Global download limit" });
  await expect(normal).not.toHaveValue("");
  const next = (await normal.inputValue()) === "1234" ? "1235" : "1234";
  await normal.fill("-1");
  await expect(page.getByText(/Enter a whole number from 0/)).toBeVisible();
  await normal.fill(next);
  await page.getByRole("textbox", { name: "Alternative download limit" }).fill("765");
  await page.getByRole("textbox", { name: "Alternative limits schedule" }).fill("mon-fri 09:00-18:00");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByRole("list", { name: "Save results" }).getByRole("listitem")).toHaveText([
    "Global download limit · Saved", "Alternative download limit · Saved", "Alternative limits schedule · Saved",
  ]);
  await page.reload();
  await expect(normal).toHaveValue(next);
  await expect(page.getByRole("textbox", { name: "Alternative download limit" })).toHaveValue("765");
  await page.getByRole("button", { name: /speed limits/ }).click();
  await expect(page.getByRole("dialog", { name: "Speed limits" })).toContainText("Schedule · mon-fri 09:00-18:00");
});

test("queue limits persist and the lease state is visible", async ({ page }) => {
  await signIn(page, "/settings/queue");
  await expect(page.getByText("No client holds the queue lease.")).toBeVisible();
  await page.getByRole("checkbox", { name: "Download queue" }).check();
  await page.getByRole("textbox", { name: "Max active downloads" }).fill("7");
  await page.getByRole("textbox", { name: "Max active seeds" }).fill("4");
  await page.getByRole("textbox", { name: "Don't count torrents slower than" }).fill("30");
  await page.getByRole("textbox", { name: /for at least/ }).fill("3");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByRole("list", { name: "Save results" }).getByRole("listitem")).toHaveCount(5);
  await page.reload();
  await expect(page.getByRole("checkbox", { name: "Download queue" })).toBeChecked();
  await expect(page.getByRole("textbox", { name: "Max active seeds" })).toHaveValue("4");
});
