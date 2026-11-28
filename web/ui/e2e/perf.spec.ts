import { expect, test } from "@playwright/test";
import process from "node:process";
import { signIn } from "./auth";
import { ready } from "./table";

// Run with RSTORRENT_E2E_TORRENTS=10000 (or 50000) pnpm e2e --grep perf-scroll.
const torrents = Number(process.env.RSTORRENT_E2E_TORRENTS ?? 0);

test("perf-scroll", async ({ page, browserName }) => {
  test.skip(torrents < 10_000, "set RSTORRENT_E2E_TORRENTS to 10000 or more");
  test.setTimeout(120_000);
  await signIn(page, "/");
  await ready(page);
  await expect(page.locator(".toolbar-readout")).toContainText(`of ${torrents.toLocaleString("en-US")} shown`, { timeout: 30_000 });

  const result = await page.evaluate(async () => {
    const body = document.querySelector<HTMLElement>(".table-body")!;
    const longTasks: number[] = [];
    const observer = PerformanceObserver.supportedEntryTypes.includes("longtask")
      ? new PerformanceObserver((list) => list.getEntries().forEach((e) => longTasks.push(e.duration)))
      : null;
    observer?.observe({ type: "longtask" });
    const frames: number[] = [];
    const work: number[] = [];
    let previous = await new Promise<number>(requestAnimationFrame);
    const until = previous + 6000; // six 1 Hz updates
    while (previous < until) {
      const now = await new Promise<number>(requestAnimationFrame);
      const start = performance.now();
      body.scrollTop = (body.scrollTop + 90) % (body.scrollHeight - body.clientHeight);
      body.dispatchEvent(new Event("scroll"));
      // Let Solid flush the row updates, then force layout, as the spike did.
      await Promise.resolve();
      body.getBoundingClientRect();
      work.push(performance.now() - start);
      frames.push(now - previous);
      previous = now;
    }
    observer?.disconnect();
    const pct = (v: number[], p: number) => [...v].sort((a, b) => a - b)[Math.ceil(p * v.length) - 1];
    const heap = (performance as unknown as { memory?: { usedJSHeapSize: number } }).memory?.usedJSHeapSize;
    return {
      workP95: pct(work, 0.95), workP99: pct(work, 0.99), frameP95: pct(frames, 0.95), frameP99: pct(frames, 0.99),
      longTasks: longTasks.length, longest: Math.max(0, ...longTasks), heapMiB: heap ? heap / 2 ** 20 : null,
    };
  });

  // Sort change to paint (WNFR-4), timed in the page from click to the next painted frame.
  const header = page.getByRole("columnheader", { name: "Size", exact: true }).getByRole("button");
  const sortMs = await header.evaluate(async (button: HTMLElement) => {
    const start = performance.now();
    button.click();
    await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    return Math.round(performance.now() - start);
  });
  await expect(page.getByRole("columnheader", { name: "Size", exact: true })).toHaveAttribute("aria-sort", "ascending");

  console.log(`${browserName} ${torrents} torrents: frame work p95 ${result.workP95.toFixed(1)} / p99 ${result.workP99.toFixed(1)} ms; ` +
    `rAF p95 ${result.frameP95.toFixed(1)} / p99 ${result.frameP99.toFixed(1)} ms; long tasks ${result.longTasks} (longest ${result.longest.toFixed(0)} ms); ` +
    `sort to paint ${sortMs} ms; heap ${result.heapMiB?.toFixed(0) ?? "n/a"} MiB`);
  expect(result.workP95).toBeLessThan(16);
  expect(sortMs).toBeLessThan(torrents > 20_000 ? 150 : 50);
});
