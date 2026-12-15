import { expect, test, type Download, type Page } from "@playwright/test";
import { randomBytes } from "node:crypto";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import { downloads } from "../playwright.config";
import { signIn } from "./auth";
import { ready, rows } from "./table";
import { cleanUp, multiFileTorrent, torrentFile, upload } from "./torrents";

const detail = (page: Page) => page.locator(".detail");

async function bytesOf(download: Download): Promise<Buffer> {
  return fs.readFileSync((await download.path())!);
}

async function pick(page: Page, name: string) {
  await page.getByPlaceholder("Filter torrents…").fill(name);
  await expect(rows(page)).toHaveCount(1);
  // The pooled row repaints just after the filter; click once it shows this torrent.
  await expect(rows(page).first()).toContainText(name);
  await rows(page).first().click();
  await expect(detail(page).locator(".detail-name")).toHaveText(name);
}

test("download a file and folders from the browser (E32.1)", async ({ page }) => {
  const dir = `${downloads}/data-e2e`;
  fs.mkdirSync(dir, { recursive: true });
  // A single file and a three-file album whose data is already there.
  const text = randomBytes(30_000);
  fs.writeFileSync(`${dir}/e2e-data.txt`, text);
  const single = torrentFile("e2e-data.txt", text.length);
  const album = multiFileTorrent("e2e-album", 3);
  for (let i = 0; i < 3; i++) {
    const folder = `${dir}/e2e-album/folder${String(i).padStart(2, "0")}`;
    fs.mkdirSync(folder, { recursive: true });
    fs.writeFileSync(`${folder}/file${String(i).padStart(5, "0")}.bin`, randomBytes(1000 + i * 100));
  }
  const pending = torrentFile("e2e-not-yet", 20_000);
  await signIn(page, "/");
  await ready(page);
  try {
    await upload(page, "e2e-data.txt", single.data, { directory: dir, start: false, skipHashCheck: true });
    await upload(page, "e2e-album", album.data, { directory: dir, start: false, skipHashCheck: true });
    await upload(page, "e2e-not-yet", pending.data, { directory: dir, start: false });

    // One file, from the Files tab.
    await pick(page, "e2e-data.txt");
    await detail(page).getByRole("tab", { name: "Files" }).click();
    const [file] = await Promise.all([page.waitForEvent("download"), detail(page).getByRole("button", { name: "Download e2e-data.txt" }).click()]);
    expect(file.suggestedFilename()).toBe("e2e-data.txt");
    expect((await bytesOf(file)).equals(text)).toBe(true);

    // A folder of the album, as a zip.
    await pick(page, "e2e-album");
    const [folder] = await Promise.all([page.waitForEvent("download"), detail(page).getByRole("button", { name: "Download folder01 as a zip" }).click()]);
    expect(folder.suggestedFilename()).toBe("folder01.zip");
    const zip = await bytesOf(folder);
    expect(zip.subarray(0, 2).toString()).toBe("PK");
    expect(zip.includes("folder01/file00001.bin")).toBe(true);
    expect(zip.includes("file00000.bin")).toBe(false);

    // The whole album from the row menu.
    await rows(page).first().click({ button: "right" });
    const [whole] = await Promise.all([page.waitForEvent("download"), page.getByRole("menuitem", { name: "Download", exact: true }).click()]);
    expect(whole.suggestedFilename()).toBe("e2e-album.zip");
    const all = await bytesOf(whole);
    for (const name of ["e2e-album/folder00/file00000.bin", "e2e-album/folder01/file00001.bin", "e2e-album/folder02/file00002.bin"]) expect(all.includes(name)).toBe(true);

    // Not downloaded yet: a message, not a broken file.
    await pick(page, "e2e-not-yet");
    await rows(page).first().click({ button: "right" });
    await page.getByRole("menuitem", { name: "Download", exact: true }).click();
    await expect(page.locator(".toast-message").filter({ hasText: "isn't fully downloaded yet" })).toHaveCount(1);
  } finally {
    await cleanUp(page, [single.hash, album.hash, pending.hash]).catch(() => undefined);
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test("inspect and copy a media report from the Files tab", async ({ page, context }) => {
  const protocols = spawnSync("ffprobe", ["-v", "error", "-protocols"], { encoding: "utf8" });
  test.skip(!protocols.stdout?.includes("\n  fd\n"), "needs ffprobe with the fd protocol");
  const dir = `${downloads}/media-inspection`;
  fs.mkdirSync(dir, { recursive: true });
  const name = "fixture-episode.wav";
  const tone = fs.readFileSync(new URL("../../internal/mediainfo/testdata/tone.wav", import.meta.url));
  fs.writeFileSync(`${dir}/${name}`, tone);
  const completed = torrentFile(name, tone.length);
  const pending = torrentFile("fixture-unfinished.wav", tone.length);
  await signIn(page, "/");
  await ready(page);
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  try {
    await upload(page, name, completed.data, { directory: dir, start: false, skipHashCheck: true });
    await upload(page, "fixture-unfinished.wav", pending.data, { directory: dir, start: false });
    await pick(page, name);
    await detail(page).getByRole("tab", { name: "Files" }).click();
    await detail(page).getByRole("button", { name: `MediaInfo for ${name}` }).click();
    const dialog = page.getByRole("dialog", { name: "MediaInfo" });
    await expect(dialog.getByRole("heading", { name: "Audio 1" })).toBeVisible();
    await expect(dialog.getByText("8000 Hz", { exact: true })).toBeVisible();
    await dialog.getByRole("button", { name: "Copy report" }).click();
    await expect.poll(() => page.evaluate(() => navigator.clipboard.readText())).toContain("Sample rate: 8000 Hz");
    await page.keyboard.press("Escape");
    await expect(dialog).toHaveCount(0);
    await detail(page).getByRole("row", { name: /fixture-episode\.wav/ }).click({ button: "right" });
    await page.getByRole("menuitem", { name: "MediaInfo" }).click();
    await expect(dialog.getByRole("heading", { name: "Audio 1" })).toBeVisible();
    await dialog.getByRole("button", { name: "Done" }).click();
    await pick(page, "fixture-unfinished.wav");
    await expect(detail(page).getByRole("button", { name: "MediaInfo for fixture-unfinished.wav" })).toBeDisabled();
  } finally {
    await cleanUp(page, [completed.hash, pending.hash]).catch(() => undefined);
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
