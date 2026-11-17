import { execFileSync } from "node:child_process";
import { appendFileSync, existsSync, mkdirSync, writeFileSync } from "node:fs";
import { join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { Client } from "@modelcontextprotocol/sdk/client/index.js";
import { StdioClientTransport } from "@modelcontextprotocol/sdk/client/stdio.js";
import { detectChallenge } from "../measure";
import { selectTargets, type Target } from "../targets";
import { CRAFT_ARGS, planCapture, type ToolCall } from "./plan";

const CRAFT = "craft-anything-cli";
// Deep captures of long pages at three widths with a noise pass take minutes, past the SDK's 60 s default.
const CALL_TIMEOUT_MS = 30 * 60_000;
const REPO_ROOT = fileURLToPath(new URL("../../../", import.meta.url));

type CallRecord = ToolCall & {
  isError: boolean;
  durationMs: number;
  result: unknown;
};

function today(): string {
  return new Date().toLocaleDateString("en-CA", { timeZone: "America/Bogota" });
}

function outRoot(out: string | undefined): string {
  if (!out)
    throw new Error(
      "Set BENCH_PRIVATE_DIR or pass --out=<dir> outside the repo",
    );
  const dir = resolve(out);
  if (!relative(REPO_ROOT, dir).startsWith(".."))
    throw new Error(`Captures stay outside the repo: ${dir}`);
  return dir;
}

function openedTitle(result: unknown): string {
  const r = result as { structuredContent?: { result?: { title?: string } } };
  return r.structuredContent?.result?.title ?? "";
}

/** Runs the planned calls for one target; returns false if any call failed. */
async function captureTarget(target: Target, root: string): Promise<boolean> {
  const name = `${target.id}-${today()}`;
  const dir = join(root, "craft", name);
  const project = join(root, "craft", `${name}.cany`);
  if (existsSync(dir))
    throw new Error(
      `${dir} already exists; move it away or pass another --out`,
    );
  mkdirSync(dir, { recursive: true });
  const log = join(dir, "calls.jsonl");

  const client = new Client({ name: "benchmark-craft", version: "0.0.0" });
  await client.connect(
    new StdioClientTransport({ command: CRAFT, args: CRAFT_ARGS(project) }),
  );
  let ok = true;
  try {
    for (const call of planCapture(target, dir)) {
      const started = performance.now();
      const result = await client.callTool(call, undefined, {
        timeout: CALL_TIMEOUT_MS,
        resetTimeoutOnProgress: true,
      });
      const record: CallRecord = {
        ...call,
        isError: Boolean(result.isError),
        durationMs: Math.round(performance.now() - started),
        result,
      };
      appendFileSync(log, `${JSON.stringify(record)}\n`);
      console.log(
        `${target.id} ${call.name} ${record.isError ? "ERROR" : "ok"} ${record.durationMs} ms`,
      );
      if (record.isError) ok = false;

      if (call.name === "web_site_open") {
        if (record.isError) return false;
        const title = openedTitle(result);
        if (detectChallenge(title, "")) {
          writeFileSync(
            join(dir, "blocked.json"),
            `${JSON.stringify({ url: call.arguments.url, title }, null, 2)}\n`,
          );
          await client.callTool({ name: "web_site_close", arguments: {} });
          console.log(`${target.id} blocked by a bot check; skipped`);
          return true;
        }
      }
    }
  } finally {
    await client.close();
  }

  execFileSync(
    CRAFT,
    [
      "report",
      "--html",
      "--project",
      project,
      "--out",
      join(dir, "report.html"),
    ],
    { stdio: "inherit" },
  );
  return ok;
}

async function main(): Promise<void> {
  const { values } = parseArgs({
    options: {
      target: { type: "string" },
      out: { type: "string" },
      "sereno-url": { type: "string" },
    },
  });
  const ids = values.target
    ?.split(",")
    .map((id) => id.trim())
    .filter(Boolean);
  if (!ids?.length) throw new Error("Pass --target=<id>[,<id>...]");
  const root = outRoot(values.out ?? process.env.BENCH_PRIVATE_DIR);
  const targets = selectTargets({
    serenoUrl: values["sereno-url"] ?? process.env.BENCH_SERENO_URL ?? "",
    ids,
  });
  if (!targets.length)
    throw new Error(
      `No target matches --target=${ids.join(",")}; Sereno needs --sereno-url=<origin> or BENCH_SERENO_URL`,
    );

  let ok = true;
  for (const target of targets) {
    try {
      ok = (await captureTarget(target, root)) && ok;
    } catch (error) {
      console.error(`${target.id}: ${(error as Error).message}`);
      ok = false;
    }
  }
  if (!ok) process.exitCode = 1;
}

await main();
