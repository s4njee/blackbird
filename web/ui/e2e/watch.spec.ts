import { expect, test } from "@playwright/test";
import fs from "node:fs";
import { downloads } from "../playwright.config";
import { signIn } from "./auth";
import { serious } from "./axe";
import { ready, rows } from "./table";
import { call, cleanUp, torrentFile } from "./torrents";

/** Writes a file as a finished copy would: with a modification time in the past. */
function drop(path: string, data: Buffer | string) {
  fs.writeFileSync(path, data);
  const past = new Date(Date.now() - 60_000);
  fs.utimesSync(path, past, past);
}

test("a watched folder adds dropped torrents and reports bad files (E31.4)", async ({ page }) => {
  test.setTimeout(90_000);
  const folder = `${downloads}/watch-e2e`;
  const name = "e2e-watched";
  const { data, hash } = torrentFile(name, 20_000);
  await signIn(page, "/settings/directories");
  try {
    await page.getByRole("button", { name: "Add a watched folder" }).click();
    const group = page.getByRole("group", { name: "Watched folder 1" });
    // Only inside a download root.
    await group.getByRole("textbox", { name: "Folder" }).fill("/elsewhere/watch");
    await page.getByRole("button", { name: "Save watched folders" }).click();
    await expect(page.getByRole("alert")).toContainText("must be inside a download root");

    await group.getByRole("textbox", { name: "Folder" }).fill(folder);
    await group.getByRole("textbox", { name: "Label" }).fill("Watched e2e");
    await group.getByRole("textbox", { name: "Tags" }).fill("dropped");
    await group.getByRole("checkbox", { name: "Start torrents when added" }).uncheck();
    expect(await serious(page, ".settings-content")).toEqual([]);
    await page.getByRole("button", { name: "Save watched folders" }).click();
    await expect(page.getByText("Watched folders saved.")).toBeVisible();
    await page.reload();
    await expect(page.getByRole("group", { name: "Watched folder 1" }).getByRole("textbox", { name: "Folder" })).toHaveValue(folder);
    await expect(page.getByRole("group", { name: "Watched folder 1" }).getByRole("textbox", { name: "Tags" })).toHaveValue("dropped");

    // Drop a .torrent and a broken one; the server looks every 10 seconds.
    await page.goto("/");
    await ready(page);
    drop(`${folder}/${name}.torrent`, data);
    drop(`${folder}/broken.torrent`, "not a torrent");
    await page.getByPlaceholder("Filter torrents…").fill(name);
    await expect(rows(page)).toHaveCount(1, { timeout: 30_000 });
    await expect(rows(page).first()).toContainText("Watched e2e");
    // Reported once, as a warning toast.
    const warning = page.locator(".toast-message").filter({ hasText: /Skipped broken\.torrent in the watched folder .*it isn't a valid \.torrent file/ });
    await expect(warning).toHaveCount(1, { timeout: 30_000 });
    await expect.poll(() => fs.existsSync(`${folder}/.added/${name}.torrent`)).toBe(true);
    expect(fs.existsSync(`${folder}/${name}.torrent`)).toBe(false);
    expect(fs.existsSync(`${folder}/broken.torrent`)).toBe(true);
  } finally {
    await call(page, "PUT", "watch-folders", { folders: [] });
    await cleanUp(page, [hash]).catch(() => undefined);
    fs.rmSync(folder, { recursive: true, force: true });
  }
});
