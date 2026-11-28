import { expect, test } from "@playwright/test";
import { signIn } from "./auth";
import { ready } from "./table";

const labels = (page: import("@playwright/test").Page) => page.locator(".header-label").allTextContents();

test("hide, show, resize, reorder and reset columns; the layout persists", async ({ page }) => {
  await signIn(page, "/");
  await ready(page);
  await page.locator(".table-header").click({ button: "right", position: { x: 400, y: 10 } });
  await page.getByRole("menuitem", { name: /Tracker/ }).click();
  expect(await labels(page)).not.toContain("Tracker");
  await page.locator(".table-header").click({ button: "right", position: { x: 400, y: 10 } });
  await page.getByRole("menuitem", { name: /Info hash/ }).click();
  expect((await labels(page)).at(-1)).toBe("Info hash");

  // Resize Size by dragging its edge.
  const size = page.getByRole("columnheader", { name: /Size/ });
  const before = (await size.boundingBox())!.width;
  const handle = size.locator(".header-resize");
  const box = (await handle.boundingBox())!;
  await page.mouse.move(box.x + box.width / 2, box.y + 5);
  await page.mouse.down();
  await page.mouse.move(box.x + 40, box.y + 5, { steps: 4 });
  await page.mouse.up();
  expect((await size.boundingBox())!.width).toBeGreaterThan(before + 30);

  // Drag Ratio before Size.
  await page.getByRole("columnheader", { name: /Ratio/ }).dragTo(size);
  const order = await labels(page);
  expect(order.indexOf("Ratio")).toBeLessThan(order.indexOf("Size"));

  await page.waitForTimeout(700);
  await page.reload();
  await ready(page);
  expect(await labels(page)).toEqual(order);

  await page.locator(".table-header").click({ button: "right", position: { x: 400, y: 10 } });
  await page.getByRole("menuitem", { name: "Reset columns" }).click();
  expect(await labels(page)).toEqual(["Name", "Size", "Done", "Status", "Seeds/Peers", "Down", "Up", "ETA", "Ratio", "Label", "Added", "Tracker"]);
  await page.waitForTimeout(700);
});
