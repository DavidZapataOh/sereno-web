import { execFile } from "node:child_process";
import { readFile, stat } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import { expect, test } from "@playwright/test";
import { readRun } from "../run-store";

const ROOT = fileURLToPath(new URL("..", import.meta.url));
const PROFILE_WIDTHS = { mobile: 390, tablet: 768, desktop: 1440 };

async function pngWidth(path: string): Promise<number> {
  return (await readFile(path)).readUInt32BE(16);
}

test("page and journey flows run across profiles", async () => {
  test.setTimeout(300_000);
  const runDir = join(ROOT, ".out", "runs", `selftest-${Date.now()}`);
  await promisify(execFile)(
    join(ROOT, "node_modules", ".bin", "playwright"),
    [
      "test",
      "-c",
      "playwright.config.ts",
      "--project=mobile",
      "--project=tablet",
      "--project=desktop",
      "--output",
      join(runDir, "playwright"),
    ],
    {
      cwd: ROOT,
      env: {
        ...process.env,
        BENCH_FIXTURES: "1",
        BENCH_TARGETS: "fixture-light,fixture-challenge,fixture-late-challenge",
        BENCH_RUN_DIR: runDir,
      },
    },
  );

  const run = await readRun(runDir);
  for (const [profile, width] of Object.entries(PROFILE_WIDTHS)) {
    const light = run.find(
      (r) =>
        r.targetId === "fixture-light" &&
        r.flow === "home" &&
        r.profile === profile,
    );
    expect(light?.status).toBe("ok");
    expect(light?.metrics?.lcp).toBeGreaterThan(0);
    expect(light?.a11y?.violations).toEqual([]);
    expect(light?.screenshots).toHaveLength(1);
    expect(await pngWidth(join(runDir, light!.screenshots[0]))).toBe(width);

    const challenge = run.find(
      (r) => r.targetId === "fixture-challenge" && r.profile === profile,
    );
    expect(challenge?.status).toBe("blocked");
    expect(challenge?.metrics).toBeUndefined();

    const late = run.find(
      (r) => r.targetId === "fixture-late-challenge" && r.profile === profile,
    );
    expect(late?.status).toBe("blocked");
    expect(late?.metrics).toBeUndefined();

    const journey = run.find(
      (r) =>
        r.targetId === "fixture-light" &&
        r.flow === "calculator" &&
        r.profile === profile,
    );
    expect(journey?.status).toBe("ok");
    expect(journey?.flowMs).toBeGreaterThan(0);
    expect(journey?.video).toBeTruthy();
    expect((await stat(join(runDir, journey!.video!))).size).toBeGreaterThan(0);
  }
});
