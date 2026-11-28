import { defineConfig, devices } from "@playwright/test";

const port = 18082;

export default defineConfig({
  testDir: "./e2e",
  use: { baseURL: `http://127.0.0.1:${port}` },
  projects: [{ name: "chromium", use: { ...devices["Desktop Chrome"] } }],
  webServer: {
    // A fresh users file with one account (see e2e/auth.ts) for every run.
    command:
      "VITE_GALLERY=1 make -C .. build && rm -rf e2e/.state && " +
      "printf 'e2e-password\\n' | ../bin/rstorrent-web user add e2e --config e2e/config.toml --password-stdin && " +
      "../bin/rstorrent-web serve --config e2e/config.toml",
    env: { RSTORRENT_WEB_LISTEN: `127.0.0.1:${port}` },
    url: `http://127.0.0.1:${port}/healthz`,
  },
});
