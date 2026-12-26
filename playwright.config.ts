import { defineConfig } from "@playwright/test";

const port = Number(process.env.E2E_PORT ?? 5175);
const bridge = process.env.TILLPOINT_BIN ?? "cargo run --quiet -p tillpoint-bridge";

export default defineConfig({
  testDir: "e2e",
  workers: 1,
  timeout: 30_000,
  reporter: "list",
  use: { baseURL: `http://127.0.0.1:${port}`, viewport: { width: 1280, height: 800 } },
  // A fresh data directory per run: the journeys start at the setup wizard.
  webServer: {
    command: `rm -rf .local/e2e && ${bridge}`,
    url: `http://127.0.0.1:${port}`,
    env: { TILLPOINT_DATA: ".local/e2e", TILLPOINT_PORT: String(port), TILLPOINT_UI: process.env.TILLPOINT_UI ?? "ui/dist" },
    timeout: 300_000,
    reuseExistingServer: false,
  },
});
