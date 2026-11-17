import { spawn } from "node:child_process";
import { readdirSync, readFileSync, rmSync } from "node:fs";
import { createServer, type IncomingHttpHeaders } from "node:http";
import type { AddressInfo } from "node:net";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { stripVTControlCharacters } from "node:util";
import { chromium } from "@playwright/test";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { startFixtureServer } from "./fixtures/server";

const PKG = fileURLToPath(new URL(".", import.meta.url));
const LHCI = join(PKG, "node_modules/.bin/lhci");
const CONFIG = fileURLToPath(
  new URL("../../apps/web/lighthouserc.json", import.meta.url),
);
const CONFIG_JSON = JSON.parse(readFileSync(CONFIG, "utf8")) as {
  ci: { upload: { outputDir: string } };
};
const REPORTS = join(PKG, CONFIG_JSON.ci.upload.outputDir);
const SECRET = "sentinel-bypass-7f3a9c";

function lhci(
  args: string[],
  secret?: string,
): Promise<{ exitCode: number | null; output: string }> {
  const env: NodeJS.ProcessEnv = {
    ...process.env,
    CHROME_PATH: chromium.executablePath(),
  };
  delete env.VERCEL_AUTOMATION_BYPASS_SECRET;
  if (secret) env.VERCEL_AUTOMATION_BYPASS_SECRET = secret;
  return new Promise((resolve, reject) => {
    const child = spawn(LHCI, args, { cwd: PKG, env });
    let output = "";
    child.stdout.on("data", (chunk) => (output += chunk));
    child.stderr.on("data", (chunk) => (output += chunk));
    child.on("error", reject);
    child.on("close", (exitCode) =>
      resolve({ exitCode, output: stripVTControlCharacters(output) }),
    );
  });
}

async function gate(url: string, secret?: string) {
  const collect = await lhci(
    ["collect", `--config=${CONFIG}`, `--url=${url}`, "--numberOfRuns=1"],
    secret,
  );
  if (collect.exitCode !== 0) return { stage: "collect", ...collect };
  return {
    stage: "assert",
    ...(await lhci(["assert", `--config=${CONFIG}`], secret)),
  };
}

function filesUnder(dir: string): string[] {
  return readdirSync(dir, { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile())
    .map((entry) => join(entry.parentPath, entry.name));
}

describe("lighthouse gate", { timeout: 300_000 }, () => {
  let server: Awaited<ReturnType<typeof startFixtureServer>>;
  beforeAll(async () => {
    server = await startFixtureServer({ bypassSecret: SECRET });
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
    const result = await gate(`${server.origin}/protected/light.html`);
    expect(result.stage).toBe("collect");
    expect(result.exitCode).not.toBe(0);
    expect(result.output).toContain("ERRORED_DOCUMENT_REQUEST");
  });

  it("protected preview passes with the bypass secret and no report contains it", async () => {
    const result = await gate(`${server.origin}/protected/light.html`, SECRET);
    expect(result.stage).toBe("assert");
    expect(result.exitCode).toBe(0);

    rmSync(REPORTS, { recursive: true, force: true });
    const upload = await lhci(["upload", `--config=${CONFIG}`], SECRET);
    expect(upload.exitCode).toBe(0);

    const files = [
      ...filesUnder(REPORTS),
      ...filesUnder(join(PKG, ".lighthouseci")),
    ];
    expect(files.some((file) => file.endsWith(".report.json"))).toBe(true);
    for (const file of files)
      expect(readFileSync(file, "utf8"), file).not.toContain(SECRET);
  });

  it("never sends the bypass to another origin the preview redirects to", async () => {
    const seen: IncomingHttpHeaders[] = [];
    const other = createServer((req, res) => {
      seen.push(req.headers);
      res.writeHead(200, { "content-type": "text/html; charset=utf-8" });
      res.end("<!doctype html><title>Otro origen</title><h1>Otro origen</h1>");
    });
    await new Promise<void>((resolve) => other.listen(0, "127.0.0.1", resolve));
    const { port } = other.address() as AddressInfo;
    const target = encodeURIComponent(`http://127.0.0.1:${port}/landing`);
    try {
      const result = await gate(
        `${server.origin}/protected/redirect?to=${target}`,
        SECRET,
      );
      expect(result.output).not.toContain("Protection bypass failed");
      expect(seen.length).toBeGreaterThan(0);
      for (const headers of seen) {
        expect(JSON.stringify(headers)).not.toContain(SECRET);
        expect(headers).not.toHaveProperty("x-vercel-set-bypass-cookie");
      }
    } finally {
      await new Promise((resolve) => other.close(resolve));
    }
  });
});
