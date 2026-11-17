import { mkdir, readdir, readFile, writeFile } from "node:fs/promises";
import { basename, join } from "node:path";
import type { A11yResult } from "./measure";
import type { ProfileName } from "./profiles";
import type { FlowId } from "./targets";
import type { PageMetrics } from "./types";

export type FlowResult = {
  targetId: string;
  flow: FlowId;
  profile: ProfileName;
  status: "ok" | "blocked" | "error";
  method: "playwright" | "craft" | "firecrawl" | "crux-only";
  metrics?: PageMetrics;
  a11y?: A11yResult;
  flowMs?: number;
  /** Paths relative to the run directory. */
  screenshots: string[];
  /** Path relative to the run directory. */
  video?: string;
  consentAccepted: boolean;
  error?: string;
};

const RESULT_FILE = "result.json";

export function flowDir(
  runDir: string,
  r: Pick<FlowResult, "targetId" | "flow" | "profile">,
): string {
  return join(runDir, r.targetId, r.flow, r.profile);
}

export async function writeResult(
  runDir: string,
  r: FlowResult,
): Promise<void> {
  const dir = flowDir(runDir, r);
  await mkdir(dir, { recursive: true });
  await writeFile(join(dir, RESULT_FILE), `${JSON.stringify(r, null, 2)}\n`);
}

export async function readRun(runDir: string): Promise<FlowResult[]> {
  let files: string[];
  try {
    files = await readdir(runDir, { recursive: true });
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code === "ENOENT") return [];
    throw error;
  }
  return Promise.all(
    files
      .filter((f) => basename(f) === RESULT_FILE)
      .map(async (f) => JSON.parse(await readFile(join(runDir, f), "utf8"))),
  );
}
