import { spawn } from "node:child_process";
import { mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { type CruxResult, fetchCrux } from "./crux";
import { fixtureTargets } from "./fixtures/targets";
import { startFixtureServer } from "./fixtures/server";
import { compare, renderMarkdown, stability } from "./report";
import { type FlowResult, readRun } from "./run-store";
import { type FlowId, selectTargets, type Target } from "./targets";

const ROOT = fileURLToPath(new URL(".", import.meta.url));
const PLAYWRIGHT = join(ROOT, "node_modules", ".bin", "playwright");
const FLOWS: FlowId[] = ["home", "calculator", "signup-start", "pricing"];
const EGRESS_TRACE = "https://www.cloudflare.com/cdn-cgi/trace";

export const USAGE =
  "Usage: pnpm bench --sereno-url=<url> [--flow=<FlowId>] [--targets=<id,id>] [--runs=2] [--bypass-secret-env=VERCEL_AUTOMATION_BYPASS_SECRET]";

type Options = {
  serenoUrl: string;
  flow?: FlowId;
  ids?: string[];
  runs: 1 | 2;
  bypassSecretEnv: string;
};

function parse(argv: string[]): Options {
  const { values } = parseArgs({
    args: argv[0] === "--" ? argv.slice(1) : argv,
    strict: true,
    options: {
      "sereno-url": { type: "string" },
      flow: { type: "string" },
      targets: { type: "string" },
      runs: { type: "string", default: "1" },
      "bypass-secret-env": {
        type: "string",
        default: "VERCEL_AUTOMATION_BYPASS_SECRET",
      },
    },
  });
  if (!values["sereno-url"]) throw new Error("--sereno-url is required");
  const url = new URL(values["sereno-url"]);
  if (url.pathname !== "/" || url.search)
    throw new Error("--sereno-url must be an origin, without a path");
  const flow = values.flow as FlowId | undefined;
  if (flow && !FLOWS.includes(flow))
    throw new Error(`--flow must be one of ${FLOWS.join(", ")}`);
  if (values.runs !== "1" && values.runs !== "2")
    throw new Error("--runs must be 1 or 2");
  const ids = values.targets
    ?.split(",")
    .map((id) => id.trim())
    .filter(Boolean);
  return {
    serenoUrl: url.origin,
    flow,
    // Sereno is always measured; --targets picks the rivals.
    ids: ids?.length ? ["sereno", ...ids] : undefined,
    runs: Number(values.runs) as 1 | 2,
    bypassSecretEnv: values["bypass-secret-env"],
  };
}

function playwright(env: NodeJS.ProcessEnv, outputDir: string): Promise<void> {
  return new Promise((resolve, reject) => {
    const child = spawn(
      PLAYWRIGHT,
      [
        "test",
        "-c",
        "playwright.config.ts",
        "--project=mobile",
        "--project=tablet",
        "--project=desktop",
        "--output",
        outputDir,
      ],
      { cwd: ROOT, env, stdio: "inherit" },
    );
    child.on("error", reject);
    // A failed or timed-out flow still writes its result, so the exit code is not the verdict.
    child.on("close", () => resolve());
  });
}

/** Country and IP version of the public egress; the address itself is never kept. */
async function egress(): Promise<string> {
  try {
    const response = await fetch(EGRESS_TRACE, {
      signal: AbortSignal.timeout(5_000),
    });
    const fields = new Map(
      (await response.text())
        .split("\n")
        .map((line) => line.split("=", 2) as [string, string]),
    );
    const loc = fields.get("loc");
    const ip = fields.get("ip");
    if (!loc || !ip) return "unknown";
    return `${loc} (${ip.includes(":") ? "IPv6" : "IPv4"})`;
  } catch {
    return "unknown";
  }
}

async function field(targets: Target[]): Promise<CruxResult[] | null> {
  const apiKey = process.env.CRUX_API_KEY;
  if (!apiKey) return null;
  const origins = [...new Set(targets.map((t) => new URL(t.origin).origin))];
  return Promise.all(
    origins.map((origin) =>
      fetchCrux(origin, { apiKey }).catch((error: Error) => {
        console.error(`CrUX unavailable for ${origin}: ${error.message}`);
        return { origin, status: "no-data" as const };
      }),
    ),
  );
}

export async function runBench(
  argv: string[],
): Promise<{ exitCode: 0 | 1; reportPath: string }> {
  let opts: Options;
  let targets: Target[];
  let fixtures: Awaited<ReturnType<typeof startFixtureServer>> | undefined;
  try {
    opts = parse(argv);
    if (
      process.env.BENCH_FIXTURES === "1" &&
      !process.env.BENCH_FIXTURE_ORIGIN
    ) {
      fixtures = await startFixtureServer();
    }
    const fixtureOrigin =
      fixtures?.origin ?? process.env.BENCH_FIXTURE_ORIGIN ?? "";
    targets = selectTargets({
      serenoUrl: opts.serenoUrl,
      ids: opts.ids,
      flow: opts.flow,
      extra:
        process.env.BENCH_FIXTURES === "1" ? fixtureTargets(fixtureOrigin) : [],
    });
    if (!targets.some((t) => t.group === "sereno"))
      throw new Error(`Sereno has no ${opts.flow} flow`);
  } catch (error) {
    await fixtures?.close();
    console.error(`${(error as Error).message}\n\n${USAGE}`);
    return { exitCode: 1, reportPath: "" };
  }

  try {
    const date = new Date().toISOString();
    const runId = date.replace(/[:.]/g, "-");
    const outDir = join(ROOT, ".out", runId);
    const env: NodeJS.ProcessEnv = {
      ...process.env,
      BENCH_SERENO_URL: opts.serenoUrl,
      BENCH_TARGETS: targets.map((t) => t.id).join(","),
      BENCH_FLOW: opts.flow ?? "",
      BENCH_BYPASS_SECRET: process.env[opts.bypassSecretEnv] ?? "",
    };
    if (fixtures) env.BENCH_FIXTURE_ORIGIN = fixtures.origin;

    const runs: FlowResult[][] = [];
    for (let i = 1; i <= opts.runs; i++) {
      const runDir = join(outDir, `run-${i}`);
      await playwright(
        { ...env, BENCH_RUN_DIR: runDir },
        join(runDir, "playwright"),
      );
      const results = await readRun(runDir);
      if (!results.length) throw new Error(`Run ${i} produced no results`);
      runs.push(results);
    }

    const all = runs.flat();
    const rivals: Record<string, FlowResult[]> = {};
    for (const r of all)
      if (r.targetId !== "sereno") (rivals[r.targetId] ??= []).push(r);
    const [crux, egressCountry] = await Promise.all([field(targets), egress()]);
    const table = compare(
      all.filter((r) => r.targetId === "sereno"),
      rivals,
      crux,
    );
    const meta = {
      runId,
      date,
      egress: egressCountry,
      serenoUrl: opts.serenoUrl,
    };

    const reportPath = join(outDir, "report.md");
    await mkdir(outDir, { recursive: true });
    await writeFile(reportPath, renderMarkdown(table, meta));
    await writeFile(
      join(outDir, "report.json"),
      `${JSON.stringify({ meta, table }, null, 2)}\n`,
    );
    if (runs.length === 2)
      await writeFile(
        join(outDir, "stability.json"),
        `${JSON.stringify(stability(runs[0], runs[1]), null, 2)}\n`,
      );

    const failed =
      table.budgetViolations.some((v) => v.severity === "error") ||
      table.rows.some((r) => r.verdict === "worse");
    return { exitCode: failed ? 1 : 0, reportPath };
  } finally {
    await fixtures?.close();
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const { exitCode, reportPath } = await runBench(process.argv.slice(2));
  if (reportPath) console.log(`Report: ${reportPath}`);
  process.exit(exitCode);
}
