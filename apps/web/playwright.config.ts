import { defineConfig } from "@playwright/test";

const baseURL = process.env.BASE_URL ?? "http://localhost:3000";

const chromium = { browserName: "chromium" as const };

function staticProject(width: number, height: number) {
  return {
    name: `static-${width}`,
    testMatch: /parity|bundle|links|tax-rules/,
    use: {
      ...chromium,
      viewport: { width, height },
      reducedMotion: "reduce" as const,
    },
  };
}

export default defineConfig({
  testDir: "./e2e",
  snapshotPathTemplate: "e2e/.snapshots/{projectName}/{arg}{ext}",
  fullyParallel: true,
  retries: 0,
  reporter: [["list"]],
  // The bypass secret reaches only the target, through e2e/test.ts (e2e/bypass.ts).
  use: { baseURL },
  projects: [
    staticProject(390, 844),
    staticProject(768, 1024),
    staticProject(1440, 900),
    staticProject(1920, 1080),
    {
      name: "meter",
      testMatch: /meter|filing/,
      use: { ...chromium, viewport: { width: 390, height: 844 } },
    },
    {
      name: "waitlist",
      testMatch: /waitlist/,
      use: { ...chromium, viewport: { width: 1440, height: 900 } },
    },
    {
      name: "bypass",
      testMatch: /bypass\.spec\.ts$/,
      use: chromium,
    },
    {
      name: "motion-1440",
      testMatch: /rive/,
      use: {
        ...chromium,
        viewport: { width: 1440, height: 900 },
        reducedMotion: "no-preference",
      },
    },
  ],
  webServer: process.env.BASE_URL
    ? undefined
    : {
        command: "pnpm start",
        url: "http://localhost:3000",
        reuseExistingServer: false,
      },
});
