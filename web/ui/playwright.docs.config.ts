import { defineConfig, devices } from "@playwright/test";
import path from "node:path";

// Live screenshots for the user guide (plan E38.1): `pnpm shots` writes
// docs-site/public/shots/<scene>.png from the running console. The mock
// rtorrent is frozen at one moment and the browser's clock is set to it, so
// runs agree to within a few pixels of rendering noise; a capture replaces
// the committed image only when it differs by more than that
// (--update-snapshots=changed). `pnpm shots:check` fails instead.
export const frozenAt = 1_796_000_000; // 2026-11-30 22:13 UTC
const port = 18090;
const state = path.resolve(import.meta.dirname, "e2e/.state-docs");

export default defineConfig({
  testDir: "./e2e/docs",
  snapshotPathTemplate: "../../docs-site/public/shots/{arg}{ext}",
  expect: { toHaveScreenshot: { maxDiffPixels: 40, animations: "disabled", caret: "hide" } },
  testMatch: /\.shots\.ts$/,
  workers: 1,
  use: {
    baseURL: `http://127.0.0.1:${port}`,
    ...devices["Desktop Chrome"],
    viewport: { width: 1440, height: 860 },
    deviceScaleFactor: 1,
    colorScheme: "dark",
    locale: "en-GB",
    timezoneId: "UTC",
    // The shots hide clock-driven parts with a style tag, which the console's CSP forbids.
    bypassCSP: true,
  },
  webServer: [
    {
      command: `../../target/release/blackbird-testkit mock --torrents 240 --tcp 127.0.0.1:15690 --frozen ${frozenAt}`,
      port: 15690,
    },
    {
      command:
        `make -C .. build && rm -rf e2e/.state-docs && mkdir -p ${state}/downloads && ` +
        `sed 's#@STATE@#${state}#' e2e/docs/config.toml > e2e/docs/config.gen.toml && ` +
        "printf 'docs-password\\n' | ../bin/blackbird user add alex --config e2e/docs/config.gen.toml --password-stdin && " +
        "../bin/blackbird serve --config e2e/docs/config.gen.toml",
      env: { BLACKBIRD_LISTEN: `127.0.0.1:${port}` },
      url: `http://127.0.0.1:${port}/readyz`,
    },
  ],
});
