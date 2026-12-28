import { defineConfig } from "@playwright/test";

const port = Number(process.env.E2E_PORT ?? 1431);

export default defineConfig({
  testDir: "tests/e2e",
  testMatch: "**/*.e2e.ts",
  timeout: 15_000,
  use: {
    baseURL: `http://127.0.0.1:${port}`,
    // Use an already installed Chromium instead of the one Playwright downloads.
    launchOptions: { executablePath: process.env.E2E_CHROMIUM },
  },
  webServer: {
    command: `node node_modules/vite/bin/vite.js --host 127.0.0.1 --port ${port}`,
    url: `http://127.0.0.1:${port}/tests/e2e/harness.html`,
    reuseExistingServer: false,
    timeout: 30_000,
  },
});
