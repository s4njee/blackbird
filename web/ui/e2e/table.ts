import { expect, type Page } from "@playwright/test";

/** Visible data rows, in display order. */
export const rows = (page: Page) => page.locator(".row:not([hidden])");

export async function readout(page: Page) {
  return (await page.locator(".toolbar-readout").textContent())!.replace(/\s+/g, " ").trim();
}

export async function selected(page: Page) {
  return Number((await readout(page)).split(" ")[0].replace(/,/g, ""));
}

export async function ready(page: Page) {
  await expect(rows(page).first()).toBeVisible();
}

/** Clicks a column header's sort button. */
export async function sortBy(page: Page, label: string) {
  await page.getByRole("columnheader", { name: label, exact: true }).getByRole("button").click();
}

/** Sort by Name so row order is stable while rates change. */
export async function sortByName(page: Page) {
  await sortBy(page, "Name");
  await expect(page.getByRole("columnheader", { name: "Name", exact: true })).toHaveAttribute("aria-sort", "ascending");
}
