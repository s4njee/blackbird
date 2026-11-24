import { defineConfig, devices } from "@playwright/test";

const port = 18082;

export default defineConfig({
  testDir: "./e2e",
  use: { baseURL: `http://127.0.0.1:${port}` },
  projects: [{ name: "chromium", use: { ...devices["Desktop Chrome"] } }],
  webServer: {
    command: `make -C .. build && ../bin/rstorrent-web serve --config e2e/config.toml`,
    env: { RSTORRENT_WEB_LISTEN: `127.0.0.1:${port}` },
    url: `http://127.0.0.1:${port}/healthz`,
  },
});
