import solid from "@solidjs/vite-plugin";
import { defineConfig } from "vitest/config";

const listen = process.env.RSTORRENT_WEB_LISTEN ?? "127.0.0.1:8080";
const backend = process.env.RSTORRENT_WEB_DEV_BACKEND ?? `http://${listen}`;

export default defineConfig({
  plugins: [solid()],
  server: {
    host: "127.0.0.1",
    strictPort: true,
    proxy: {
      "/healthz": backend,
      "/api": { target: backend, ws: true },
    },
  },
  test: {
    environment: "jsdom",
    include: ["src/**/*.test.ts?(x)"],
  },
});
