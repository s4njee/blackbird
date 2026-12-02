import { expect, test } from "@playwright/test";
import { account, signIn } from "./auth";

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
  await page.getByRole("link", { name: "Blackbird" }).click();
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

test("a partial save keeps the failed value editable", async ({ page }) => {
  await signIn(page, "/settings/bandwidth");
  const get = await page.request.get("/api/v1/settings");
  const { values } = await get.json();
  await page.route("**/api/v1/settings", (route) => route.request().method() === "PATCH"
    ? route.fulfill({ json: {
      values: { ...values, "throttle.global_down.max_rate": 808 },
      failed: [{ key: "throttle.global_up.max_rate", fault: "Daemon refused this rate" }],
    } }) : route.continue());
  const download = page.getByRole("textbox", { name: "Global download limit" });
  const upload = page.getByRole("textbox", { name: "Global upload limit" });
  await download.fill("808");
  await upload.fill("809");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByRole("list", { name: "Save results" })).toContainText("Global upload limit · Daemon refused this rate");
  await expect(upload).toHaveValue("809");
  await expect(upload).toHaveAttribute("aria-invalid", "true");
  await page.getByRole("button", { name: "Revert", exact: true }).click();
  await expect(download).toHaveValue("808");
  await expect(upload).toHaveValue(String(values["throttle.global_up.max_rate"]));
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

test("stop seeding at ratio is saved in rtorrent and read back (E26.2)", async ({ page }) => {
  await signIn(page, "/settings/queue");
  const on = page.getByRole("checkbox", { name: "Stop seeding at ratio" });
  const min = page.getByRole("textbox", { name: "…once the ratio reaches" });
  const max = page.getByRole("textbox", { name: "Or once the ratio passes" });
  const upload = page.getByRole("textbox", { name: "…and it has uploaded" });
  await expect(on).not.toBeChecked();
  await expect(min).toHaveValue("200");
  await expect(upload).toHaveValue("20");
  // Limits no mock torrent reaches, so other specs keep their seeding torrents.
  await min.fill("99999");
  await max.fill("0");
  await upload.fill("1048576");
  await on.check();
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByRole("list", { name: "Save results" }).getByRole("listitem")).toHaveCount(4);
  await page.reload();
  await expect(on).toBeChecked();
  await expect(min).toHaveValue("99999");
  await expect(upload).toHaveValue("1048576");
  const snippet = await (await page.request.get("/api/v1/settings/rc-snippet")).json();
  expect(snippet.text).toContain("group.seeding.ratio.enable =");
  await on.uncheck();
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByRole("list", { name: "Save results" }).getByRole("listitem")).toHaveCount(1);
  await page.reload();
  await expect(on).not.toBeChecked();
});

test("directory rules and label preferences persist, and rename relabels torrents", async ({ page }) => {
  await signIn(page, "/settings/directories");
  await expect(page.getByRole("heading", { name: "Download roots" })).toBeVisible();
  await expect(page.getByText(/\/downloads$/, { exact: false }).first()).toBeVisible();
  const rule = page.getByRole("textbox", { name: "Move completed to" });
  await rule.fill("relative/{label}");
  await expect(page.getByText("Enter a clean absolute path, optionally containing {label}.")).toBeVisible();
  await rule.fill("/downloads/completed/{label}");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByRole("list", { name: "Save results" })).toContainText("Move completed to · Saved");
  await page.reload();
  await expect(rule).toHaveValue("/downloads/completed/{label}");

  await page.getByRole("link", { name: "Labels", exact: true }).click();
  const names = page.getByRole("combobox", { name: "Label", exact: true });
  await expect(names.getByRole("option", { name: "Software", exact: true })).toHaveCount(1);
  await names.selectOption("Software");
  await page.getByRole("textbox", { name: "Label name" }).fill("Software e2e");
  await page.getByRole("textbox", { name: "Default save path" }).fill("/downloads/software");
  await page.getByRole("combobox", { name: "Label colour" }).selectOption("up");
  const relabel = page.waitForResponse((response) => response.url().endsWith("/api/v1/torrents/actions") && response.ok());
  await page.getByRole("button", { name: "Save label" }).click();
  await expect(page.getByText("Label saved.")).toBeVisible();
  const { ok: hashes } = await (await relabel).json();
  expect(hashes.length).toBeGreaterThan(0);
  await page.reload();
  await names.selectOption("Software e2e");
  await expect(page.getByRole("textbox", { name: "Default save path" })).toHaveValue("/downloads/software");
  await expect(page.getByRole("combobox", { name: "Label colour" })).toHaveValue("up");

  try {
    page.once("dialog", (dialog) => void dialog.accept());
    await page.getByRole("button", { name: "Clear label", exact: true }).click();
    await expect(page.getByText("Label cleared.")).toBeVisible();
    await expect(names.getByRole("option", { name: "Software e2e", exact: true })).toHaveCount(0);
  } finally {
    // Restore exactly the fixture torrents changed by this test.
    await page.evaluate(async (restored) => {
      const session = await (await fetch("/api/v1/session")).json();
      const response = await fetch("/api/v1/torrents/actions", {
        method: "POST", headers: { "Content-Type": "application/json", "X-CSRF-Token": session.csrfToken },
        body: JSON.stringify({ action: "set_label", label: "Software", hashes: restored }),
      });
      if (!response.ok) throw new Error("fixture restore failed");
    }, hashes);
  }
});

test("interface preferences reset columns and request notification permission", async ({ page, context }) => {
  await context.grantPermissions(["notifications"]);
  await page.addInitScript(() => {
    const request = Notification.requestPermission.bind(Notification);
    Notification.requestPermission = (...args) => {
      document.documentElement.dataset.notificationRequested = "true";
      return request(...args);
    };
  });
  await signIn(page, "/settings/interface");
  await page.getByRole("button", { name: "Blue", exact: true }).click();
  await expect(page.locator("html")).toHaveAttribute("data-accent", "blue");
  await page.getByRole("button", { name: "Reset columns" }).click();
  await expect(page.locator(".toast-message").getByText("Table columns reset")).toBeVisible();
  await page.getByRole("checkbox", { name: "Notify on completion and errors" }).click();
  await expect(page.locator("html")).toHaveAttribute("data-notification-requested", "true");
  await expect(page.getByRole("checkbox", { name: "Notify on completion and errors" })).toBeEnabled();
  await page.reload();
  await expect(page.getByRole("checkbox", { name: "Notify on completion and errors" })).toBeChecked();
  await expect(page.getByRole("button", { name: "Blue", exact: true })).toHaveAttribute("aria-pressed", "true");
});

test("advanced settings show catalogue and generated configuration", async ({ page, context }) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  await signIn(page, "/settings/advanced");
  await expect(page.getByText("polling.full", { exact: true })).toBeVisible();
  await expect(page.getByText("protocol.pex", { exact: true })).toBeAttached();
  await expect(page.locator("pre")).toContainText("Generated by rstorrent-web");
  await page.getByRole("button", { name: "Copy configuration" }).click();
  await expect.poll(() => page.evaluate(() => navigator.clipboard.readText())).toContain("Generated by rstorrent-web");
});

test("account revokes another browser and changes the fixture password", async ({ page, browser }) => {
  await signIn(page, "/settings/general");
  const other = await browser.newContext();
  try {
    const peer = await other.newPage();
    await signIn(peer, "/settings/general");
    await page.reload();
    await page.getByRole("button", { name: "Revoke session" }).first().click();
    await expect(page.getByText("Session revoked.")).toBeVisible();
    const change = async (current: string, next: string) => {
      await page.getByLabel("Current password").fill(current);
      await page.getByLabel("New password").fill(next);
      await page.getByRole("button", { name: "Change password" }).click();
      await expect(page.getByText("Password changed. Other sessions have ended.")).toBeVisible();
      await expect(page.getByRole("heading", { name: "Account" })).toBeVisible();
    };
    await change(account.password, "e2e-new-password");
    await change("e2e-new-password", account.password);
  } finally {
    await other.close();
  }
});
