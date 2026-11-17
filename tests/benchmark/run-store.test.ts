import { mkdtemp, readFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { type FlowResult, flowDir, readRun, writeResult } from "./run-store";

const result = (over: Partial<FlowResult>): FlowResult => ({
  targetId: "a",
  flow: "home",
  profile: "mobile",
  status: "ok",
  method: "playwright",
  screenshots: [],
  consentAccepted: false,
  ...over,
});

describe("run store", () => {
  it("writes each result under target, flow and profile and reads them back", async () => {
    const runDir = await mkdtemp(join(tmpdir(), "bench-run-"));
    const a = result({});
    const b = result({ targetId: "b", flow: "pricing", profile: "desktop" });
    await writeResult(runDir, a);
    await writeResult(runDir, b);
    expect(
      JSON.parse(
        await readFile(
          join(runDir, "b", "pricing", "desktop", "result.json"),
          "utf8",
        ),
      ),
    ).toEqual(b);
    expect(flowDir(runDir, b)).toBe(join(runDir, "b", "pricing", "desktop"));
    const run = await readRun(runDir);
    expect(run.sort((x, y) => x.targetId.localeCompare(y.targetId))).toEqual([
      a,
      b,
    ]);
  });

  it("reads an empty run", async () => {
    expect(await readRun(join(tmpdir(), "bench-run-missing"))).toEqual([]);
  });
});
