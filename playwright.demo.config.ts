import { defineConfig } from "@playwright/test";

// The browser demo build, served as static files exactly as it is published.
const port = Number(process.env.E2E_PORT ?? 5176);

export default defineConfig({
  testDir: "e2e-demo",
  workers: 1,
  timeout: 60_000,
  reporter: "list",
  use: { baseURL: `http://127.0.0.1:${port}`, viewport: { width: 1280, height: 800 } },
  webServer: {
    command: `npm --prefix ui exec -- vite preview ui --mode demo --host 127.0.0.1 --port ${port} --strictPort`,
    url: `http://127.0.0.1:${port}`,
    reuseExistingServer: false,
  },
});
