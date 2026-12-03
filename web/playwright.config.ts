import { defineConfig, devices } from '@playwright/test';
import { testContextOptions } from './e2e/support';

const browserTests = '**/*.browser.spec.ts';

export default defineConfig({
  testDir: './e2e',
  outputDir: '../.local/web-qa/playwright-results',
  workers: 1,
  timeout: 45_000,
  expect: { timeout: 8_000 },
  reporter: 'line',
  use: {
    ...testContextOptions(),
    trace: 'off',
    screenshot: 'off',
    video: 'off',
  },
  projects: [
    {
      name: 'chromium',
      testMatch: [browserTests, '**/*.api.spec.ts'],
      use: { ...devices['Desktop Chrome'] },
    },
    {
      name: 'firefox',
      testMatch: browserTests,
      use: { ...devices['Desktop Firefox'] },
    },
    {
      name: 'webkit',
      testMatch: browserTests,
      use: { ...devices['Desktop Safari'] },
    },
    {
      name: 'mobile-webkit',
      testMatch: browserTests,
      use: { ...devices['iPhone 13'] },
    },
  ],
});
