import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { defineConfig } from "@playwright/test";
import { contextOptions, type ProfileName } from "./profiles";

const OUT = fileURLToPath(new URL(".out", import.meta.url));
// Set once in the main process so every worker writes to the same run.
process.env.BENCH_RUN_DIR ??= join(
  OUT,
  "runs",
  new Date().toISOString().replace(/[:.]/g, "-"),
);

const FLOW_PROFILES: ProfileName[] = ["mobile", "tablet", "desktop"];

export default defineConfig({
  outputDir: join(OUT, "playwright"),
  reporter: "list",
  globalSetup: "./flows/global-setup.ts",
  projects: [
    {
      name: "selftest",
      testDir: "selftest",
      testMatch: "**/*.spec.ts",
      use: { browserName: "chromium", ...contextOptions("mobile") },
    },
    ...FLOW_PROFILES.map((profile) => ({
      name: profile,
      testDir: "flows",
      testMatch: "**/*.spec.ts",
      // Throttled real pages load twice (check, then measure), run axe and take a full-page capture.
      timeout: 240_000,
      use: {
        browserName: "chromium" as const,
        ...contextOptions(profile),
        navigationTimeout: 60_000,
        actionTimeout: 15_000,
      },
    })),
  ],
});
