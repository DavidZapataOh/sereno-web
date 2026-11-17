import { spawn } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { stripVTControlCharacters } from "node:util";
import { chromium } from "@playwright/test";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { startFixtureServer } from "./fixtures/server";

const LHCI = fileURLToPath(
  new URL("./node_modules/.bin/lhci", import.meta.url),
);
const CONFIG = fileURLToPath(
  new URL("../../apps/web/lighthouserc.json", import.meta.url),
);

function lhci(
  cwd: string,
  args: string[],
): Promise<{ exitCode: number | null; output: string }> {
  return new Promise((resolve, reject) => {
    const child = spawn(LHCI, args, {
      cwd,
      env: { ...process.env, CHROME_PATH: chromium.executablePath() },
    });
    let output = "";
    child.stdout.on("data", (chunk) => (output += chunk));
    child.stderr.on("data", (chunk) => (output += chunk));
    child.on("error", reject);
    child.on("close", (exitCode) =>
      resolve({ exitCode, output: stripVTControlCharacters(output) }),
    );
  });
}

async function gate(url: string) {
  const cwd = mkdtempSync(join(tmpdir(), "lhci-gate-"));
  try {
    const collect = await lhci(cwd, [
      "collect",
      `--config=${CONFIG}`,
      `--url=${url}`,
      "--numberOfRuns=1",
    ]);
    if (collect.exitCode !== 0) return { stage: "collect", ...collect };
    return {
      stage: "assert",
      ...(await lhci(cwd, ["assert", `--config=${CONFIG}`])),
    };
  } finally {
    rmSync(cwd, { recursive: true, force: true });
  }
}

describe("lighthouse gate", { timeout: 300_000 }, () => {
  let server: Awaited<ReturnType<typeof startFixtureServer>>;
  beforeAll(async () => {
    server = await startFixtureServer();
  });
  afterAll(() => server.close());

  it("heavy page fails the gate", async () => {
    const result = await gate(`${server.origin}/heavy.html`);
    expect(result.stage).toBe("assert");
    expect(result.exitCode).not.toBe(0);
    expect(result.output).toMatch(
      /resource-summary\.script\.size failure for maxNumericValue/,
    );
  });

  it("light page passes the gate", async () => {
    const result = await gate(`${server.origin}/light.html`);
    expect(result.output).not.toContain("failed assertion");
    expect(result.exitCode).toBe(0);
  });

  it("401 preview fails collect", async () => {
    const result = await gate(`${server.origin}/401`);
    expect(result.stage).toBe("collect");
    expect(result.exitCode).not.toBe(0);
    expect(result.output).toContain("ERRORED_DOCUMENT_REQUEST");
  });
});
