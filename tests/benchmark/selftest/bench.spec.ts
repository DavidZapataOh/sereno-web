import { readFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import { expect, test } from "@playwright/test";
import { runBench } from "../bench";
import { startFixtureServer } from "../fixtures/server";
import { readRun } from "../run-store";

const BYPASS_HEADER = "x-vercel-protection-bypass";
const SECRET = "sentinel-bench-bypass-41c2";
const SAVED = ["BENCH_FIXTURES", "BENCH_FIXTURE_ORIGIN", "CRUX_API_KEY"];

let rivals: Awaited<ReturnType<typeof startFixtureServer>>;
let saved: Record<string, string | undefined>;

test.describe.configure({ mode: "serial", timeout: 300_000 });

test.beforeAll(async () => {
  saved = Object.fromEntries(SAVED.map((k) => [k, process.env[k]]));
  rivals = await startFixtureServer();
  process.env.BENCH_FIXTURES = "1";
  process.env.BENCH_FIXTURE_ORIGIN = rivals.origin;
  delete process.env.CRUX_API_KEY;
});

test.afterAll(async () => {
  for (const [k, v] of Object.entries(saved))
    if (v === undefined) delete process.env[k];
    else process.env[k] = v;
  await rivals.close();
});

async function sereno(
  index: string,
  bypassSecret?: string,
): Promise<Awaited<ReturnType<typeof startFixtureServer>>> {
  return startFixtureServer({ index, bypassSecret });
}

test("heavy sereno vs light rival exits 1", async () => {
  const site = await sereno("/heavy.html");
  try {
    const { exitCode, reportPath } = await runBench([
      `--sereno-url=${site.origin}`,
      "--targets=fixture-light",
      "--flow=home",
    ]);
    expect(exitCode).toBe(1);
    const md = await readFile(reportPath, "utf8");
    expect(md).toContain("worse");
    expect(md).toContain("jsBytes");
    expect(md).toContain("CRUX_API_KEY not set");
    const json = JSON.parse(
      await readFile(join(dirname(reportPath), "report.json"), "utf8"),
    );
    expect(json.table.rows.length).toBeGreaterThan(0);
  } finally {
    await site.close();
  }
});

test("light sereno vs heavy rival exits 0", async () => {
  const site = await sereno("/light.html");
  try {
    const { exitCode, reportPath } = await runBench([
      `--sereno-url=${site.origin}`,
      "--targets=fixture-heavy",
      "--flow=home",
    ]);
    expect(await readFile(reportPath, "utf8")).not.toMatch(/\| worse \|/);
    expect(exitCode).toBe(0);
  } finally {
    await site.close();
  }
});

test("two runs write stability.json", async () => {
  const site = await sereno("/light.html");
  try {
    const { reportPath } = await runBench([
      `--sereno-url=${site.origin}`,
      "--targets=fixture-light",
      "--flow=home",
      "--runs=2",
    ]);
    const stability = JSON.parse(
      await readFile(join(dirname(reportPath), "stability.json"), "utf8"),
    );
    expect(stability.sameRows).toBe(true);
  } finally {
    await site.close();
  }
});

test("bypass header reaches only sereno's origin", async () => {
  const site = await sereno("/protected/light.html", SECRET);
  process.env.BENCH_TEST_BYPASS = SECRET;
  try {
    const { reportPath } = await runBench([
      `--sereno-url=${site.origin}`,
      "--targets=fixture-light",
      "--flow=home",
      "--bypass-secret-env=BENCH_TEST_BYPASS",
    ]);
    const run = await readRun(join(dirname(reportPath), "run-1"));
    const ours = run.filter((r) => r.targetId === "sereno");
    expect(ours).toHaveLength(3);
    for (const r of ours) expect(r.status).toBe("ok");

    expect(site.requests.some((r) => r.headers[BYPASS_HEADER])).toBe(true);
    expect(rivals.requests.length).toBeGreaterThan(0);
    expect(rivals.requests.filter((r) => r.headers[BYPASS_HEADER])).toEqual([]);
    for (const name of ["report.md", "report.json"])
      expect(
        await readFile(join(dirname(reportPath), name), "utf8"),
      ).not.toContain(SECRET);
  } finally {
    delete process.env.BENCH_TEST_BYPASS;
    await site.close();
  }
});

test("sereno behind protection without a secret exits 1", async () => {
  const site = await sereno("/protected/light.html", SECRET);
  const saved = process.env.VERCEL_AUTOMATION_BYPASS_SECRET;
  delete process.env.VERCEL_AUTOMATION_BYPASS_SECRET;
  const errors: string[] = [];
  const original = console.error;
  console.error = (...args: unknown[]) => errors.push(args.join(" "));
  try {
    const { exitCode, reportPath } = await runBench([
      `--sereno-url=${site.origin}`,
      "--targets=fixture-light",
      "--flow=home",
    ]);
    expect(exitCode).toBe(1);
    expect(await readFile(reportPath, "utf8")).toContain("401");
    expect(errors.join("\n")).toContain("Sereno was not measured");
  } finally {
    console.error = original;
    if (saved !== undefined)
      process.env.VERCEL_AUTOMATION_BYPASS_SECRET = saved;
    await site.close();
  }
});

test("missing --sereno-url prints usage and exits 1", async () => {
  const errors: string[] = [];
  const original = console.error;
  console.error = (...args: unknown[]) => errors.push(args.join(" "));
  try {
    expect(await runBench(["--flow=home"])).toEqual({
      exitCode: 1,
      reportPath: "",
    });
  } finally {
    console.error = original;
  }
  expect(errors.join("\n")).toContain("Usage: pnpm bench --sereno-url=");
});
