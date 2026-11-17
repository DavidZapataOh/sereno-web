import { defineConfig } from "@playwright/test";
import { CONTEXT, PROFILES } from "./profiles";

export default defineConfig({
  outputDir: ".out/playwright",
  reporter: "list",
  projects: [
    {
      name: "selftest",
      testDir: "selftest",
      testMatch: "**/*.spec.ts",
      use: {
        browserName: "chromium",
        viewport: PROFILES.mobile.viewport,
        deviceScaleFactor: PROFILES.mobile.deviceScaleFactor,
        ...CONTEXT,
      },
    },
  ],
});
