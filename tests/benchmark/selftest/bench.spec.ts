import { execFile } from "node:child_process";
import { readdir, readFile } from "node:fs/promises";
import { createServer } from "node:net";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import { expect, test } from "@playwright/test";
import { runBench } from "../bench";
import { startFixtureServer } from "../fixtures/server";
import { readRun } from "../run-store";

const BYPASS_HEADER = "x-vercel-protection-bypass";
const SECRET = "sentinel-bench-bypass-41c2";
const ROOT = fileURLToPath(new URL("..", import.meta.url));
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

async function closedOrigin(): Promise<string> {
  const server = createServer();
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address() as { port: number };
  await new Promise((resolve) => server.close(resolve));
  return `http://127.0.0.1:${port}`;
}

async function textFiles(dir: string): Promise<string[]> {
  const entries = await readdir(dir, { recursive: true, withFileTypes: true });
  return Promise.all(
    entries
      .filter((e) => e.isFile() && /\.(json|md)$/.test(e.name))
      .map((e) => readFile(join(e.parentPath, e.name), "utf8")),
  );
}

test("a failed bypass request keeps the secret out of results, reports and output", async () => {
  const origin = await closedOrigin();
  const { stdout, stderr } = await promisify(execFile)(
    join(ROOT, "node_modules", ".bin", "tsx"),
    [
      "bench.ts",
      `--sereno-url=${origin}`,
      "--targets=fixture-light",
      "--flow=home",
      "--bypass-secret-env=BENCH_TEST_BYPASS",
    ],
    { cwd: ROOT, env: { ...process.env, BENCH_TEST_BYPASS: SECRET } },
  ).catch((error: { code: number; stdout: string; stderr: string }) => {
    expect(error.code).toBe(1);
    return error;
  });
  const reportPath = /^Report: (.+)$/m.exec(stdout)?.[1];
  expect(reportPath).toBeTruthy();
  const outDir = dirname(reportPath!);

  const run = await readRun(join(outDir, "run-1"));
  const ours = run.filter((r) => r.targetId === "sereno");
  expect(ours).toHaveLength(3);
  for (const r of ours) {
    expect(r.status).toBe("error");
    expect(r.error).toBe(`Protection bypass request to ${origin} failed`);
  }
  expect(stderr).toContain("Sereno was not measured");

  const files = await textFiles(outDir);
  expect(files.length).toBeGreaterThanOrEqual(5);
  for (const text of [...files, stdout, stderr])
    expect(text).not.toContain(SECRET);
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
