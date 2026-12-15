import { expect, test, type Page } from "@playwright/test";
import { signIn } from "./auth";
import { readout, ready, rows } from "./table";

const status = (page: Page) => page.getByRole("list", { name: "Status" });
const group = (page: Page, name: string) => status(page).getByRole("button", { name: new RegExp(`^${name} [\\d,]+$`) });
const countOf = async (page: Page, name: string) => Number((await group(page, name).locator(".sidebar-count").textContent())!.replace(/,/g, ""));
const shown = async (page: Page) => Number((await readout(page)).match(/([\d,]+) of/)![1].replace(/,/g, ""));

test("Completed, Active, Inactive, Queued and Stalled views (E29.1)", async ({ page }) => {
  await signIn(page, "/");
  await ready(page);
  const names = await status(page).getByRole("button").locator(".sidebar-label").allTextContents();
  expect(names).toEqual(["All", "Downloading", "Seeding", "Completed", "Active", "Inactive", "Stopped", "Queued", "Stalled", "Checking", "Error"]);

  // Active and Inactive split everything; Completed overlaps Seeding. Read every count in
  // one DOM pass so a live update between reads can't mix two frames.
  const counts = Object.fromEntries(
    await status(page)
      .getByRole("button")
      .evaluateAll((buttons) =>
        buttons.map((button) => [
          button.querySelector(".sidebar-label")?.textContent ?? "",
          Number((button.querySelector(".sidebar-count")?.textContent ?? "").replace(/,/g, "")),
        ]),
      ),
  );
  expect(counts.Active + counts.Inactive).toBe(counts.All);
  expect(counts.Completed).toBeGreaterThanOrEqual(counts.Seeding);

  await group(page, "Completed").click();
  await expect(page).toHaveURL(/status=completed/);
  await expect(rows(page).first()).toBeVisible();
  for (const text of await rows(page).locator(".cell-done .progress-text").allTextContents()) expect(text).toBe("100%");

  await group(page, "Active").click();
  await expect(page).toHaveURL(/status=active/);
  await expect.poll(() => shown(page)).toBeGreaterThan(0);
  // Every row shown is moving data one way or the other.
  const rates = await rows(page).evaluateAll((list) => list.map((row) => [...row.querySelectorAll(".cell-down, .cell-up")].map((c) => c.textContent)));
  for (const [down, up] of rates) expect(down !== "—" || up !== "—").toBe(true);

  await group(page, "Stalled").click();
  for (const text of await rows(page).locator(".cell-status").allTextContents()) expect(text).toMatch(/^Stalled/);

  // A shared URL selects the view, and a selector acts on the same rows.
  await page.goto("/?status=inactive");
  await ready(page);
  await expect(group(page, "Inactive")).toHaveAttribute("aria-pressed", "true");
  expect(await shown(page)).toBe(await countOf(page, "Inactive"));
});
