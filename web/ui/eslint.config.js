import js from "@eslint/js";
import solid from "eslint-plugin-solid/configs/v2";
import tseslint from "typescript-eslint";

export default [
  { ignores: ["dist/**", "playwright-report/**", "test-results/**", "src/lib/live/protocol.ts"] },
  js.configs.recommended,
  ...tseslint.configs.recommended,
  { ...solid.recommended, files: ["src/**/*.{ts,tsx}"] },
];
