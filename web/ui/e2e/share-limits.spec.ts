import { expect, test, type Page } from "@playwright/test";
import { signIn } from "./auth";
import { serious } from "./axe";
import { ready, rows } from "./table";
import { call } from "./torrents";

const general = (page: Page, key: string) =>
  page.locator(".detail .general-row").filter({ has: page.getByText(key, { exact: true }) }).locator(".general-value");

test("seeding limits preview what they would stop before saving (E31.2)", async ({ page }) => {
  await signIn(page, "/settings/seeding");
  const seeding = page.getByRole("textbox", { name: "Seeding time limit" });
  await expect(seeding).toHaveValue("");
  await expect(page.getByText(/There is no global ratio|The global ratio/)).toBeVisible();

  // A one-minute limit would stop every seeding torrent: the dry run says so, and nothing is saved.
  await seeding.fill("1m");
  const preview = page.getByRole("region", { name: "What these limits would do now" });
  await expect(preview.getByRole("heading")).toHaveText(/^Saving these limits would act on \d+ torrents? now$/);
  await expect(preview.getByRole("listitem").first()).toContainText(/seeded for .* ≥ 1m \(global\); stopped\./);
  const levels = await call<{ global: { seedingMinutes?: number } }>(page, "GET", "share-limits");
  expect(levels.global.seedingMinutes).toBeUndefined();
  await page.getByRole("textbox", { name: "Seeding time limit" }).fill("soon");
  await expect(page.getByText("Enter a time such as 90m, 36h or 3d, or none.")).toBeVisible();
  await expect(page.getByRole("button", { name: "Save seeding limits" })).toBeDisabled();

  // Limits nothing reaches save and read back.
  await seeding.fill("3650d");
  await page.getByRole("combobox", { name: "When a limit is reached" }).selectOption("remove");
  await page.getByRole("textbox", { name: "Minimum seeding time" }).fill("3d");
  await expect(preview.getByRole("heading")).toHaveText("Saving these limits wouldn't act on anything right now");
  expect(await serious(page, ".settings-content")).toEqual([]);
  await page.getByRole("button", { name: "Save seeding limits" }).click();
  await expect(page.getByText("Seeding limits saved.")).toBeVisible();
  await page.reload();
  await expect(seeding).toHaveValue("3650d");
  await expect(page.getByRole("textbox", { name: "Minimum seeding time" })).toHaveValue("3d");
  // Put it back.
  await call(page, "PUT", "share-limits", { global: {}, labels: {}, minimumSeedingMinutes: 0 });
});

test("labels and torrents set their own limits; the table and General tab show them (E31.2)", async ({ page }) => {
  await signIn(page, "/settings/labels");
  // A label's limits.
  const label = await page.getByRole("combobox", { name: "Label", exact: true }).locator("option").nth(1).getAttribute("value");
  await page.getByRole("combobox", { name: "Label", exact: true }).selectOption(label!);
  await page.getByRole("textbox", { name: "Ratio limit" }).fill("50");
  await page.getByRole("button", { name: "Save label" }).click();
  await expect(page.getByText("Label saved.")).toBeVisible();
  const levels = await call<{ labels: Record<string, { ratio?: number }> }>(page, "GET", "share-limits");
  expect(levels.labels[label!]).toEqual({ ratio: 50 });

  try {
    // A seeding torrent with that label inherits it; its own limit overrides.
    await page.goto(`/?status=seeding&label=${encodeURIComponent(label!)}`);
    await ready(page);
    let target = rows(page).first();
    if ((await rows(page).count()) === 0) {
      await page.goto("/?status=seeding");
      await ready(page);
      target = rows(page).first();
    }
    await target.click({ button: "right" });
    await page.getByRole("menuitem", { name: "Share limits…" }).click();
    const dialog = page.getByRole("dialog", { name: "Share limits" });
    await expect(dialog.locator(".limits-in-force")).toContainText("Then");
    await dialog.getByRole("textbox", { name: "Ratio limit" }).fill("999");
    await dialog.getByRole("textbox", { name: "Seeding time limit" }).fill("none");
    expect(await serious(page, "[role=dialog]")).toEqual([]);
    await dialog.getByRole("button", { name: "Save" }).click();
    await expect(dialog).toBeHidden();

    // The General tab names the level each limit comes from.
    await target.click();
    await page.locator(".detail").getByRole("tab", { name: "General" }).click();
    await expect(general(page, "Ratio limit")).toHaveText("999.00 (this torrent)");
    await expect(general(page, "Seeding limit")).toHaveText("none (this torrent)");

    // Reopened, the dialog shows the torrent's own values.
    await target.click({ button: "right" });
    await page.getByRole("menuitem", { name: "Share limits…" }).click();
    await expect(dialog.getByRole("textbox", { name: "Ratio limit" })).toHaveValue("999.00");
    await expect(dialog.locator(".limits-in-force")).toContainText("999.00 (this torrent)");

    // The optional columns.
    await page.keyboard.press("Escape");
    for (const name of [/Seeding time/, /Share limit/]) {
      await page.locator(".table-header").click({ button: "right", position: { x: 400, y: 10 } });
      await page.getByRole("menuitem", { name }).click();
    }
    const limitCell = target.locator(".cell").last();
    await expect(limitCell).toHaveText(/^\d+%$/);
    await expect(limitCell).toHaveAttribute("title", /^Ratio [\d.]+ of 999\.00 \(this torrent\)$/);
    await expect(target.locator(".cell").nth(-2)).toHaveText(/^(\d+d \d{2}h|\d+h \d{2}m|\d+m \d{2}s|\d+s)$/);

    // Clear own limits: back to the label's.
    await target.click({ button: "right" });
    await page.getByRole("menuitem", { name: "Share limits…" }).click();
    await dialog.getByRole("button", { name: "Clear own limits" }).click();
    await expect(general(page, "Ratio limit")).toHaveText(/\(label “.*”\)$|\(rtorrent's ratio group\)$|^none$/);
  } finally {
    await call(page, "PUT", "share-limits", { global: {}, labels: {}, minimumSeedingMinutes: 0 });
    await page.locator(".table-header").click({ button: "right", position: { x: 400, y: 10 } });
    await page.getByRole("menuitem", { name: "Reset columns" }).click();
  }
});
