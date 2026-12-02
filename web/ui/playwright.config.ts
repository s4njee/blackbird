import { defineConfig, devices } from "@playwright/test";
import path from "node:path";
import process from "node:process";

const port = 18082;
const daemonUrl = process.env.RSTORRENT_E2E_DAEMON_URL;
/** Torrents in the mock daemon; perf runs raise it (RSTORRENT_E2E_TORRENTS=10000). */
export const torrents = Number(process.env.RSTORRENT_E2E_TORRENTS ?? 300);
/** The server's state and its one download root; e2e specs put torrent data here. */
export const state = path.resolve(import.meta.dirname, "e2e/.state");
export const downloads = `${state}/downloads`;
export const sessions = `${state}/session`;

export default defineConfig({
  testDir: "./e2e",
  use: { baseURL: `http://127.0.0.1:${port}`, viewport: { width: 1600, height: 900 }, actionTimeout: 10_000 },
  projects: [
    { name: "chromium", use: { ...devices["Desktop Chrome"], viewport: { width: 1600, height: 900 } } },
    // Firefox runs the performance check only (E17.2); the full matrix is E23.6.
    { name: "firefox", testMatch: /perf\.spec\.ts/, use: { ...devices["Desktop Firefox"], viewport: { width: 1600, height: 900 } } },
  ],
  workers: 1,
  webServer: [
    ...(!daemonUrl ? [{
      // The Rust mock rtorrent (cargo build --release -p rstorrent-testkit).
      command: `../../target/release/rstorrent-testkit mock --torrents ${torrents} --tcp 127.0.0.1:15600`,
      port: 15600,
    }] : []),
    {
      // A fresh users file with one account (see e2e/auth.ts) for every run.
      command:
        `VITE_GALLERY=1 make -C .. build && rm -rf e2e/.state && mkdir -p ${downloads}/archive ${state}/session && ` +
        `sed 's#@STATE@#${state}#' e2e/config.toml > e2e/config.gen.toml && ` +
        "printf 'e2e-password\\n' | ../bin/rstorrent-web user add e2e --config e2e/config.gen.toml --password-stdin && " +
        "../bin/rstorrent-web serve --config e2e/config.gen.toml",
      env: { RSTORRENT_WEB_LISTEN: `127.0.0.1:${port}`, ...(daemonUrl ? { RSTORRENT_WEB_DAEMON_URL: daemonUrl } : {}) },
      url: `http://127.0.0.1:${port}/readyz`,
    },
  ],
});
