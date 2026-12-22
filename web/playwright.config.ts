import { defineConfig, devices } from '@playwright/test';

// The station page against the made-up data in mock/server.ts, one dev server per scenario.
// No daemon or database: these check the page shows everything INVENTORY.md lists, in each
// state, at phone and desktop sizes. The daemon's side is tested in Rust.
const scenarios = { full: 5301, calm: 5302, down: 5303 } as const;

export default defineConfig({
  testDir: 'tests/e2e',
  forbidOnly: !!process.env.CI,
  retries: 0,
  timeout: 30_000,
  expect: { timeout: 10_000 },
  reporter: process.env.CI ? [['list'], ['html', { open: 'never' }]] : [['list']],
  use: { trace: 'retain-on-failure', screenshot: 'only-on-failure' },
  projects: [
    { name: 'desktop', use: { ...devices['Desktop Chrome'], viewport: { width: 1440, height: 900 } } },
    { name: 'phone', use: { ...devices['Pixel 7'] } }
  ],
  webServer: Object.entries(scenarios).map(([scenario, port]) => ({
    command: `pnpm exec vite --port ${port} --strictPort --bypass-lock`,
    env: { MW_MOCK: scenario },
    url: `http://localhost:${port}/`,
    reuseExistingServer: !process.env.CI
  }))
});

export const urls = Object.fromEntries(
  Object.entries(scenarios).map(([k, port]) => [k, `http://localhost:${port}/`])
) as Record<keyof typeof scenarios, string>;
