import { defineConfig } from "@playwright/test";

const baseURL = process.env.BASE_URL ?? "http://localhost:3000";
const bypass = process.env.VERCEL_AUTOMATION_BYPASS_SECRET;

const chromium = { browserName: "chromium" as const };

function staticProject(width: number, height: number) {
  return {
    name: `static-${width}`,
    testMatch: /parity|bundle|links/,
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
  use: {
    baseURL,
    extraHTTPHeaders: bypass
      ? { "x-vercel-protection-bypass": bypass }
      : undefined,
  },
  projects: [
    staticProject(390, 844),
    staticProject(768, 1024),
    staticProject(1440, 900),
    staticProject(1920, 1080),
    {
      name: "waitlist",
      testMatch: /waitlist/,
      use: { ...chromium, viewport: { width: 1440, height: 900 } },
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
