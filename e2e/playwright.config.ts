import { defineConfig, devices } from '@playwright/test';

// The tests change the site's settings, so they run one at a time.
export default defineConfig({
  testDir: '.',
  workers: 1,
  fullyParallel: false,
  timeout: 120_000,
  reporter: [['list']],
  use: {
    baseURL: process.env.BASE_URL ?? 'http://host.docker.internal:3100',
  },
  projects: [
    { name: 'desktop-light', use: { ...devices['Desktop Chrome'], colorScheme: 'light' } },
    {
      name: 'phone-dark',
      use: { ...devices['Desktop Chrome'], viewport: { width: 375, height: 800 }, colorScheme: 'dark' },
    },
  ],
});
