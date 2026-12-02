import { expect, test, type Page } from "@playwright/test";
import { signIn } from "./auth";
import { serious } from "./axe";
import { readout, ready, rows, selected, sortByName } from "./table";

const sidebar = (page: Page) => page.getByRole("navigation", { name: "Filters" });
const item = (page: Page, name: RegExp) => sidebar(page).getByRole("button", { name });
const countOf = async (page: Page, name: RegExp) => Number((await item(page, name).locator(".sidebar-count").textContent())!.replace(/,/g, ""));
const shown = async (page: Page) => Number((await readout(page)).match(/([\d,]+) of/)![1].replace(/,/g, ""));

test("labels and trackers filter, combine, count faceted and persist (E18.2–E18.4)", async ({ page }) => {
  await signIn(page, "/");
  await ready(page);
  await expect(sidebar(page).getByRole("heading", { name: "Labels" })).toBeVisible();
  await expect(sidebar(page).getByRole("heading", { name: "Trackers" })).toBeVisible();
  // Every label has a colour square.
  const labelItems = sidebar(page).locator(".label-swatch");
  expect(await labelItems.count()).toBeGreaterThan(1);

  // A label filters the table, shows in the URL, and its count is what's shown.
  const first = sidebar(page).getByRole("button").filter({ has: page.locator(".label-swatch") }).first();
  const label = (await first.locator(".sidebar-label").textContent())!;
  const labelCount = Number((await first.locator(".sidebar-count").textContent())!.replace(/,/g, ""));
  await first.click();
  await expect(first).toHaveAttribute("aria-pressed", "true");
  await expect(page).toHaveURL(new RegExp(`label=${encodeURIComponent(label === "unlabeled" ? "" : label)}`));
  expect(await shown(page)).toBe(labelCount);

  // Groups AND together; status counts follow the label (faceted).
  const seedingWithLabel = await countOf(page, /^Seeding/);
  await item(page, /^Seeding/).click();
  expect(await shown(page)).toBe(seedingWithLabel);
  await expect(page).toHaveURL(/status=seeding/);

  // A tracker narrows further; trackers are sorted by count, with the full name as a tooltip.
  // Tracker hosts: the Trackers list after its All and All-trackers-failing rows.
  const trackers = sidebar(page).getByRole("list", { name: "Trackers" }).getByRole("button", { name: /\./ });
  const counts = await trackers.locator(".sidebar-count").allTextContents();
  const numbers = counts.map((c) => Number(c.replace(/,/g, "")));
  expect([...numbers].sort((a, b) => b - a)).toEqual(numbers);
  const host = (await trackers.first().getAttribute("title"))!;
  expect(host).toMatch(/\./);

  // Filters survive a reload (prefs) even without the query string.
  await page.goto("/");
  await ready(page);
  await expect(page).toHaveURL(/status=seeding/);
  await expect(item(page, /^Seeding/)).toHaveAttribute("aria-pressed", "true");

  // Clicking the active item clears it.
  await item(page, /^Seeding/).click();
  await expect(sidebar(page).getByRole("list", { name: "Status" }).getByRole("button", { name: /^All [\d,]+$/ })).toHaveAttribute("aria-pressed", "true");
  await sidebar(page).getByRole("button", { name: new RegExp(`^${label}`) }).click();
  await expect(page).toHaveURL(/\/$/);
  expect(await shown(page)).toBe(300);
});

test("dragging rows onto a label labels them; New label… creates one (E18.2, E19.3)", async ({ page }) => {
  await signIn(page, "/");
  await ready(page);
  await sortByName(page);
  await rows(page).nth(0).click();
  await rows(page).nth(2).click({ modifiers: ["Shift"] });
  expect(await selected(page)).toBe(3);
  const names = await rows(page).locator(".cell-name").evaluateAll((cells) => cells.slice(0, 3).map((c) => c.textContent!));

  const target = sidebar(page).getByRole("button", { name: /^Software/ });
  const before = await countOf(page, /^Software/);
  await rows(page).nth(1).dragTo(target);
  for (const name of names) await expect(rows(page).filter({ hasText: name }).locator(".chip")).toHaveText("Software");
  await expect.poll(() => countOf(page, /^Software/)).toBeGreaterThanOrEqual(before + 1);
  expect(await selected(page)).toBe(3);

  // New label… from the toolbar: the name, an optional default folder.
  await page.getByRole("button", { name: "Set label" }).click();
  await page.getByRole("menuitem", { name: "New label…" }).click();
  const dialog = page.getByRole("dialog", { name: "Label 3 torrents" });
  await expect(dialog).toBeVisible();
  expect(await serious(page, ".modal")).toEqual([]);
  await dialog.getByRole("button", { name: "Set label" }).click();
  await expect(dialog.getByText("Enter a label")).toBeVisible();
  await dialog.getByLabel("Label", { exact: true }).fill("e2e-books");
  await dialog.getByLabel("Default folder (optional)").fill("relative/path");
  await expect(dialog.getByText("Use an absolute path, starting with /")).toBeVisible();
  await expect(dialog.getByRole("button", { name: "Set label" })).toBeDisabled();
  await dialog.getByLabel("Default folder (optional)").fill("/downloads/books");
  await dialog.getByRole("button", { name: "Set label" }).click();
  await expect(dialog).toBeHidden();
  for (const name of names) await expect(rows(page).filter({ hasText: name }).locator(".chip")).toHaveText("e2e-books");
  await expect(sidebar(page).getByRole("button", { name: /^e2e-books\s*3$/ })).toBeVisible();

  // The default folder is remembered for the label.
  await page.getByRole("button", { name: "Set label" }).click();
  await page.getByRole("menuitem", { name: "New label…" }).click();
  await page.getByRole("dialog").getByLabel("Label", { exact: true }).fill("e2e-books");
  await expect(page.getByRole("dialog").getByLabel("Default folder (optional)")).toHaveValue("/downloads/books");
  await page.keyboard.press("Escape");

  // Put the rows back as they were (unlabeled is fine for other specs).
  await page.getByRole("button", { name: "Set label" }).click();
  await page.getByRole("menuitem", { name: "No label" }).click();
  await expect(sidebar(page).getByRole("button", { name: /^e2e-books/ })).toBeHidden();
});
