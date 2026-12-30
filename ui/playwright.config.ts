import { defineConfig, devices } from '@playwright/test'

// Mocked suite: the Vite dev server with Tauri IPC replaced by fixtures
// (tests/e2e/mocked/ipc-mock.ts). Runs on any OS, no Rust build needed.
// The real-app suite (tests/e2e/real) attaches to WebView2 over CDP and
// is run separately on Windows.
export default defineConfig({
  testDir: 'tests/e2e/mocked',
  fullyParallel: true,
  // Each worker is its own Chromium process. On the Windows dev host (AV scanning each
  // new browser process) 3+ browsers starting together stall page loads for 30 s+, so
  // the default is capped; CI can raise it with --workers.
  workers: 2,
  forbidOnly: !!process.env.CI,
  // #125: the B0 trace of the one failure in 480 runs shows the whole PC frozen for ~10 s at a
  // time (page.goto took 29.3 s), not the app or Vite. Give a frozen host time; no retries,
  // so a real flake stays red.
  timeout: 90_000,
  expect: { timeout: 15_000 },
  retries: 0,
  reporter: process.env.CI ? 'github' : 'list',
  use: { baseURL: 'http://localhost:5173', trace: 'retain-on-failure' },
  projects: [
    { name: 'light', use: { ...devices['Desktop Chrome'], colorScheme: 'light', viewport: { width: 1440, height: 900 } } },
    { name: 'dark', use: { ...devices['Desktop Chrome'], colorScheme: 'dark', viewport: { width: 1440, height: 900 } } },
  ],
  webServer: { command: 'pnpm dev', url: 'http://localhost:5173', reuseExistingServer: !process.env.CI },
})
