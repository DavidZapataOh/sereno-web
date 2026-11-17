import { defineConfig } from "@playwright/test";
import { contextOptions } from "./profiles";

export default defineConfig({
  outputDir: ".out/playwright",
  reporter: "list",
  projects: [
    {
      name: "selftest",
      testDir: "selftest",
      testMatch: "**/*.spec.ts",
      use: { browserName: "chromium", ...contextOptions("mobile") },
    },
  ],
});
