import { expect, test, type Page } from "@playwright/test";
import { signIn } from "./auth";
import { serious } from "./axe";
import { readout, ready, rows, sortByName } from "./table";
import { cleanUp, hashFor, magnet } from "./torrents";

const tagsList = (page: Page) => page.getByRole("navigation", { name: "Filters" }).getByRole("list", { name: "Tags" });
const tagItem = (page: Page, tag: string) => tagsList(page).getByRole("button", { name: new RegExp(`^${tag} [\\d,]+$`) });
const tagCount = async (page: Page, tag: string) => Number((await tagItem(page, tag).locator(".sidebar-count").textContent())!.replace(/,/g, ""));
const shown = async (page: Page) => Number((await readout(page)).match(/([\d,]+) of/)![1].replace(/,/g, ""));

test("tag torrents from the toolbar, row menu, sidebar and Add dialog (E29.3)", async ({ page }) => {
  await signIn(page, "/");
  await ready(page);
  await sortByName(page);
  // The optional Tags column shows chips.
  await page.getByRole("columnheader", { name: "Name", exact: true }).click({ button: "right" });
  await page.getByRole("menuitem", { name: /Tags/ }).click();

  try {
    // New tag… on two torrents.
    await rows(page).nth(0).click();
    await rows(page).nth(1).click({ modifiers: ["Shift"] });
    await page.getByRole("toolbar", { name: "Torrent actions" }).getByRole("button", { name: "Tags", exact: true }).click();
    await page.getByRole("menuitem", { name: "New tag…" }).click();
    const dialog = page.getByRole("dialog", { name: "Tag 2 torrents" });
    await dialog.getByLabel("Tag", { exact: true }).fill("bad,tag");
    await expect(dialog.getByText("Tags can't contain commas")).toBeVisible();
    expect(await serious(page, ".modal")).toEqual([]);
    await dialog.getByLabel("Tag", { exact: true }).fill("e2e-linux");
    await dialog.getByRole("button", { name: "Add tag" }).click();
    await expect.poll(() => tagCount(page, "e2e-linux"), { timeout: 15_000 }).toBe(2);
    await expect(rows(page).nth(0).locator(".cell-tags .chip")).toHaveText("e2e-linux");

    // A partial selection shows the tag as mixed; choosing it tags them all.
    await rows(page).nth(1).click();
    await rows(page).nth(2).click({ modifiers: ["Shift"] });
    await page.getByRole("toolbar", { name: "Torrent actions" }).getByRole("button", { name: "Tags", exact: true }).click();
    const mixed = page.getByRole("menuitemcheckbox", { name: "e2e-linux" });
    await expect(mixed).toHaveAttribute("aria-checked", "mixed");
    await mixed.click();
    await expect.poll(() => tagCount(page, "e2e-linux"), { timeout: 15_000 }).toBe(3);

    // Dragging a row onto the tag adds it.
    await rows(page).nth(3).click();
    await rows(page).nth(3).dragTo(tagItem(page, "e2e-linux"));
    await expect.poll(() => tagCount(page, "e2e-linux"), { timeout: 15_000 }).toBe(4);

    // The row menu shows it checked on a tagged torrent, and unticking removes it.
    await rows(page).nth(3).click({ button: "right" });
    await page.getByRole("menuitem", { name: "Tags" }).click();
    const checked = page.getByRole("menuitemcheckbox", { name: "e2e-linux" });
    await expect(checked).toHaveAttribute("aria-checked", "true");
    await checked.click();
    await expect.poll(() => tagCount(page, "e2e-linux"), { timeout: 15_000 }).toBe(3);

    // The sidebar filters by tag, in the URL too, and tag: searches.
    await tagItem(page, "e2e-linux").click();
    await expect(page).toHaveURL(/tag=e2e-linux/);
    expect(await shown(page)).toBe(3);
    await tagItem(page, "e2e-linux").click();
    await page.getByPlaceholder("Filter torrents…").fill("tag:E2E-LIN");
    await expect.poll(() => shown(page)).toBe(3);
    await page.getByPlaceholder("Filter torrents…").fill("");

    // New torrents can be tagged in the Add dialog.
    await page.getByRole("button", { name: "Add torrent" }).first().click();
    const add = page.getByRole("dialog", { name: "Add torrent" });
    await add.getByLabel("Magnet links — one per line").fill(magnet("e2e-tagged-add"));
    await add.getByLabel("Tags (optional, comma-separated)").fill("e2e-new, e2e-linux");
    await add.getByRole("button", { name: "Add", exact: true }).click();
    await expect(add).toBeHidden();
    await expect.poll(() => tagCount(page, "e2e-new"), { timeout: 15_000 }).toBe(1);
    await expect.poll(() => tagCount(page, "e2e-linux"), { timeout: 15_000 }).toBe(4);

    // Settings › Labels renames and removes tags everywhere.
    await page.goto("/settings/labels");
    await page.getByLabel("Tag", { exact: true }).selectOption("e2e-linux");
    await page.getByLabel("Tag name").fill("e2e-renamed");
    await page.getByRole("button", { name: "Rename tag" }).click();
    await expect(page.getByText("Tag renamed.")).toBeVisible();
    await page.goto("/");
    await ready(page);
    await expect.poll(() => tagCount(page, "e2e-renamed"), { timeout: 15_000 }).toBe(4);
    await expect(tagItem(page, "e2e-linux")).toHaveCount(0);
  } finally {
    // Leave the mock as it was: no e2e tags, and no added torrent.
    await page.goto("/settings/labels");
    page.on("dialog", (d) => void d.accept());
    for (const tag of ["e2e-renamed", "e2e-linux", "e2e-new"]) {
      const option = page.getByLabel("Tag", { exact: true }).locator(`option[value="${tag}"]`);
      if (await option.count()) {
        await page.getByLabel("Tag", { exact: true }).selectOption(tag);
        await page.getByRole("button", { name: "Remove tag" }).click();
        await expect(page.getByText("Tag removed.")).toBeVisible();
      }
    }
    await cleanUp(page, [hashFor("e2e-tagged-add")]);
  }
});
