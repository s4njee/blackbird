import { expect, test, type Page } from "@playwright/test";
import { signIn } from "./auth";
import { serious } from "./axe";
import { ready, rows } from "./table";
import { cleanUp, hashFor, magnet, torrentFile } from "./torrents";

const dialog = (page: Page) => page.getByRole("dialog", { name: "Add torrent" });
const links = (page: Page) => dialog(page).getByLabel("Magnet links — one per line");

test("magnet links: bad lines marked, results per item, merge trackers (E19.7)", async ({ page }) => {
  const names = ["e2e-add-magnet-a", "e2e-add-magnet-b"];
  await signIn(page, "/");
  await ready(page);
  try {
    await page.getByRole("button", { name: "Add torrent" }).first().click();
    await expect(dialog(page)).toBeVisible();
    await expect(links(page)).toBeFocused();
    const add = dialog(page).getByRole("button", { name: "Add", exact: true });
    await expect(add).toBeDisabled();
    // Destination starts at rtorrent's default folder.
    await expect(dialog(page).getByLabel("Destination")).toHaveValue("/downloads");

    await links(page).fill(`not a link\n${magnet(names[0])}\nmagnet:?dn=no-hash`);
    await expect(dialog(page).getByText("Line 1: not a magnet link or http(s) .torrent URL")).toBeVisible();
    await expect(dialog(page).getByText("Line 3: magnet link without a BitTorrent info hash")).toBeVisible();
    await expect(dialog(page).locator(".add-bad")).toHaveCSS("color", "rgb(241, 116, 113)");
    await expect(add).toBeEnabled();
    expect(await serious(page, ".modal")).toEqual([]);
    await add.click();
    // The good line went in; the bad ones stay to be fixed.
    await expect(dialog(page).locator(".add-result-added")).toContainText(names[0]);
    await expect(links(page)).toHaveValue("not a link\nmagnet:?dn=no-hash");

    // A duplicate offers to merge trackers.
    await links(page).fill(`${magnet(names[0])}&tr=https%3A%2F%2Ftracker.e2e.example%2Fannounce\n${magnet(names[1])}`);
    await add.click();
    const duplicate = dialog(page).locator(".add-result-duplicate");
    await expect(duplicate).toContainText(`already added as ${names[0]} — merge trackers?`);
    await duplicate.getByRole("button", { name: "Merge trackers" }).click();
    await expect(dialog(page).locator(".add-result-duplicate")).toHaveCount(0);
    await page.keyboard.press("Escape");
    await expect(dialog(page)).toBeHidden();

    await page.getByPlaceholder("Filter torrents…").fill("e2e-add-magnet");
    await expect(rows(page)).toHaveCount(2);
  } finally {
    await cleanUp(page, names.map(hashFor));
  }
});

test(".torrent files: browse, label, options; Ctrl+O and Ctrl+U (E19.7)", async ({ page }) => {
  const name = "e2e-add-file";
  const { data, hash } = torrentFile(name);
  await signIn(page, "/");
  await ready(page);
  try {
    await page.locator(".table-body").focus();
    await page.keyboard.press("Control+u");
    await expect(dialog(page).getByRole("radio", { name: "Magnet / URL" })).toHaveAttribute("aria-checked", "true");
    await page.keyboard.press("Escape");
    await page.keyboard.press("Control+o");
    await expect(dialog(page).getByRole("radio", { name: ".torrent file" })).toHaveAttribute("aria-checked", "true");
    await expect(dialog(page).getByText("Drop .torrent files here")).toBeVisible();

    await dialog(page).getByLabel("Choose .torrent files").setInputFiles([
      { name: `${name}.torrent`, mimeType: "application/x-bittorrent", buffer: data },
      { name: "notes.txt", mimeType: "text/plain", buffer: Buffer.from("hi") },
    ]);
    const chosen = dialog(page).getByRole("list", { name: "Chosen files" });
    await expect(chosen).toContainText(`${name}.torrent`);
    await expect(chosen.locator(".add-file-bad")).toContainText("not a .torrent file");
    expect(await serious(page, ".modal")).toEqual([]);
    await chosen.getByRole("button", { name: "Remove notes.txt" }).click();

    await dialog(page).getByLabel("Label").selectOption({ label: "New label…" });
    await dialog(page).getByLabel("New label name").fill("e2e-files");
    await dialog(page).getByLabel("Destination").fill("/downloads/e2e");
    await dialog(page).getByLabel("Start immediately").uncheck();
    await expect(dialog(page).getByLabel("Sequential download")).toBeDisabled();
    await dialog(page).getByRole("button", { name: "Add", exact: true }).click();
    await expect(dialog(page)).toBeHidden();
    await expect(page.locator(".toast").filter({ hasText: `Added ${name}.torrent` })).toBeVisible();

    await page.getByPlaceholder("Filter torrents…").fill(name);
    await expect(rows(page)).toHaveCount(1);
    await expect(rows(page).first().locator(".chip")).toHaveText("e2e-files");
    await expect(rows(page).first().locator(".cell-status")).toHaveText("Stopped");
  } finally {
    await cleanUp(page, [hash]);
  }
});

test("dropping files anywhere and pasting magnets open the dialog (E19.8)", async ({ page }) => {
  await signIn(page, "/");
  await ready(page);
  const { data } = torrentFile("e2e-drop");
  // A drag from the desktop: dragenter shows the overlay, drop queues the files.
  const transfer = await page.evaluateHandle((bytes) => {
    const dt = new DataTransfer();
    dt.items.add(new File([new Uint8Array(bytes)], "e2e-drop.torrent", { type: "application/x-bittorrent" }));
    return dt;
  }, [...data]);
  await page.dispatchEvent(".table-body", "dragenter", { dataTransfer: transfer });
  await expect(page.locator(".drop-overlay")).toBeVisible();
  await page.dispatchEvent(".table-body", "dragover", { dataTransfer: transfer });
  await page.dispatchEvent(".table-body", "drop", { dataTransfer: transfer });
  await expect(page.locator(".drop-overlay")).toBeHidden();
  await expect(dialog(page).getByRole("list", { name: "Chosen files" })).toContainText("e2e-drop.torrent");
  await page.keyboard.press("Escape");

  // Paste on the main view.
  await page.locator(".table-body").focus();
  const link = magnet("e2e-paste");
  await page.evaluate((text) => {
    const dt = new DataTransfer();
    dt.setData("text/plain", `look: ${text}`);
    document.querySelector(".table-body")!.dispatchEvent(new ClipboardEvent("paste", { clipboardData: dt, bubbles: true }));
  }, link);
  await expect(links(page)).toHaveValue(link);
  await page.keyboard.press("Escape");

  // Pasting into the filter box is just typing.
  await page.getByPlaceholder("Filter torrents…").focus();
  await page.evaluate((text) => {
    const dt = new DataTransfer();
    dt.setData("text/plain", text);
    document.activeElement!.dispatchEvent(new ClipboardEvent("paste", { clipboardData: dt, bubbles: true }));
  }, link);
  await expect(dialog(page)).toBeHidden();
});

test("magnet handler: /add?uri= opens the dialog after login; copy magnet (E19.9)", async ({ page, context }) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  const link = magnet("e2e-handler");
  await page.addInitScript(() => {
    (window as unknown as { registered: string[] }).registered = [];
    navigator.registerProtocolHandler = (scheme: string, url: string) => (window as unknown as { registered: string[] }).registered.push(`${scheme} ${url}`);
  });
  await signIn(page, "/settings/interface");
  await page.getByRole("button", { name: "Open magnet links here" }).click();
  expect(await page.evaluate(() => (window as unknown as { registered: string[] }).registered)).toEqual(["magnet http://127.0.0.1:18082/add?uri=%s"]);

  // Signed out, the link survives the login page.
  await page.context().clearCookies();
  await page.goto(`/add?uri=${encodeURIComponent(link)}`);
  await expect(page).toHaveURL(/\/login\?next=/);
  await page.getByLabel("User name").fill("e2e");
  await page.getByLabel("Password").fill("e2e-password");
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(links(page)).toHaveValue(link);
  await expect(page).toHaveURL(/127\.0\.0\.1:18082\/(\?.*)?$/);
  await page.keyboard.press("Escape");

  // Copy magnet link builds the magnet from hash, name and trackers.
  await ready(page);
  await rows(page).first().click({ button: "right" });
  const hash = await rows(page).first().evaluate((row) => row.dataset.slot);
  expect(hash).toBeDefined();
  await page.getByRole("menuitem", { name: "Copy magnet link" }).click();
  await expect(page.locator(".toast").filter({ hasText: "Magnet link copied" })).toBeVisible();
  const copied = await page.evaluate(() => navigator.clipboard.readText());
  expect(copied).toMatch(/^magnet:\?xt=urn:btih:[0-9a-f]{40}&dn=.+&tr=/i);
});
