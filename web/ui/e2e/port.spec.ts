import { expect, test } from "@playwright/test";
import { signIn } from "./auth";
import { ready } from "./table";

test("the status bar shows whether the port is reachable (E32.3)", async ({ page }) => {
  await signIn(page, "/");
  await ready(page);
  const bar = page.locator(".statusbar");
  await expect(bar).toContainText(/Port \d+/);
  // The mock's active torrents have peers that connected in, so the port reads open.
  const state = bar.getByRole("link", { name: /^Port open: A peer connected to rtorrent in the last hour/ });
  await expect(state).toBeVisible({ timeout: 15_000 });
  await expect(state).toHaveAttribute("href", /docs\/port-forwarding\.md$/);
  await expect(state).toHaveAttribute("title", /reachable\. Opens port-forwarding help\.$/);
});
