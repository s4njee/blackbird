import { expect, test, type Page } from "@playwright/test";
import { signIn } from "./auth";
import { ready, rows, selected, sortByName } from "./table";
import { addMagnets, cleanUp, hashFor } from "./torrents";

const names = ["e2e-actions-a", "e2e-actions-b"];
const status = (page: Page, name: string) => rows(page).filter({ hasText: name }).locator(".cell-status");

/** Milliseconds from a click until the row shows the expected status. */
async function reflected(page: Page, click: () => Promise<void>, name: string, text: RegExp): Promise<number> {
  await page.evaluate(() => ((window as unknown as { t0: number }).t0 = performance.now()));
  await click();
  await expect(status(page, name)).toHaveText(text);
  return page.evaluate(() => performance.now() - (window as unknown as { t0: number }).t0);
}

test("start, pause and reannounce show at once (E19.1, WNFR-10)", async ({ page }) => {
  await signIn(page, "/");
  await addMagnets(page, names);
  try {
    await page.getByPlaceholder("Filter torrents…").fill("e2e-actions");
    await expect(rows(page)).toHaveCount(2);
    await sortByName(page);
    await rows(page).first().click();
    await expect(status(page, names[0])).toHaveText("Stopped");

    const startMs = await reflected(page, () => page.getByRole("button", { name: "Start", exact: true }).click(), names[0], /^(Downloading|Fetching metadata|Stalled)/);
    const pauseMs = await reflected(page, () => page.getByRole("button", { name: "Pause", exact: true }).click(), names[0], /^Stopped/);
    console.log(`WNFR-10: start shown in ${startMs.toFixed(0)} ms, pause in ${pauseMs.toFixed(0)} ms`);
    expect(startMs).toBeLessThan(300);
    expect(pauseMs).toBeLessThan(300);

    // Space starts a stopped selection and pauses a running one.
    await rows(page).first().click();
    await rows(page).nth(1).click({ modifiers: ["Shift"] });
    expect(await selected(page)).toBe(2);
    await page.locator(".table-body").focus();
    await page.keyboard.press(" ");
    for (const name of names) await expect(status(page, name)).not.toHaveText("Stopped");
    await page.keyboard.press(" ");
    for (const name of names) await expect(status(page, name)).toHaveText("Stopped");

    // Force reannounce from the context menu.
    await rows(page).first().click({ button: "right" });
    await page.getByRole("menuitem", { name: "Force reannounce" }).click();
    await expect(page.locator(".toast").filter({ hasText: "Reannouncing 2 torrents" })).toBeVisible();
  } finally {
    await cleanUp(page, names.map(hashFor));
  }
});

test("a refused action reverts the row and says why (E19.1)", async ({ page }) => {
  await signIn(page, "/");
  await addMagnets(page, [names[0]]);
  try {
    await page.getByPlaceholder("Filter torrents…").fill(names[0]);
    await expect(rows(page)).toHaveCount(1);
    await rows(page).first().click();
    // The torrent goes away behind the console's back, so rtorrent refuses the start.
    await page.route("**/api/v1/torrents/actions", (route) =>
      route.fulfill({ json: { ok: [], failed: [{ hash: hashFor(names[0]), fault: "Could not find info-hash." }] } }),
    );
    await page.getByRole("button", { name: "Start", exact: true }).click();
    await expect(page.locator(".toast-error")).toContainText("Could not find info-hash.");
    await expect(status(page, names[0])).toHaveText("Stopped");
    await page.unroute("**/api/v1/torrents/actions");
  } finally {
    await cleanUp(page, [hashFor(names[0])]);
  }
});

test("recheck confirms when it would interrupt downloads (E19.2)", async ({ page }) => {
  await signIn(page, "/");
  await ready(page);
  // Something stopped rechecks straight away.
  await page.getByRole("button", { name: /^Stopped/ }).click();
  await rows(page).first().click();
  await page.getByRole("button", { name: "Force recheck" }).click();
  await expect(page.getByRole("dialog")).toBeHidden();

  // Something downloading asks first.
  await page.getByRole("button", { name: /^Downloading/ }).click();
  await rows(page).first().click();
  await rows(page).nth(1).click({ modifiers: ["Shift"] });
  await page.getByRole("button", { name: "Force recheck" }).click();
  const dialog = page.getByRole("dialog", { name: "Force recheck?" });
  await expect(dialog).toContainText("Rechecking 2 downloading torrents pauses them while they're checked.");
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await expect(dialog).toBeHidden();
  await page.getByRole("button", { name: "Force recheck" }).click();
  await dialog.getByRole("button", { name: "Recheck" }).click();
  await page.getByRole("button", { name: /^Checking/ }).click();
  await expect(rows(page).first()).toBeVisible();
});

test("priority up and down, shown in the Priority column (E19.5)", async ({ page }) => {
  await signIn(page, "/");
  await addMagnets(page, [names[1]]);
  try {
    // Show the optional Priority column.
    await page.getByRole("columnheader", { name: "Name", exact: true }).click({ button: "right" });
    await page.getByRole("menuitem", { name: /Priority/ }).click();
    await page.getByPlaceholder("Filter torrents…").fill(names[1]);
    await expect(rows(page)).toHaveCount(1);
    const priority = rows(page).first().locator(".cell-priority");
    await expect(priority).toHaveText("Normal");
    await rows(page).first().click();
    const changePriority = async (step: "Raise" | "Lower") => {
      await page.getByRole("toolbar", { name: "Torrent actions" }).getByRole("button", { name: /^Priority/ }).click();
      await page.getByRole("menuitem", { name: step }).click();
    };
    await changePriority("Raise");
    await expect(priority).toHaveText("High");
    await expect(page.getByRole("toolbar", { name: "Torrent actions" }).getByRole("button", { name: /^Priority/ })).toBeEnabled();
    await changePriority("Lower");
    await changePriority("Lower");
    await expect(priority).toHaveText("Low");
    // It sticks once the server confirms.
    await page.waitForTimeout(1500);
    await expect(priority).toHaveText("Low");
  } finally {
    await cleanUp(page, [hashFor(names[1])]);
  }
});
