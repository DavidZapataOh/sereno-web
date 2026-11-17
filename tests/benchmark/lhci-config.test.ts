import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { BUDGETS } from "./budgets";

type Assertion = [string, { maxNumericValue: number }];
type MatrixEntry = {
  matchingUrlPattern: string;
  aggregationMethod: string;
  assertions: Record<string, Assertion>;
};

const config = JSON.parse(
  readFileSync(
    fileURLToPath(new URL("../../apps/web/lighthouserc.json", import.meta.url)),
    "utf8",
  ),
) as {
  ci: {
    collect: {
      numberOfRuns: number;
      puppeteerScript: string;
      settings?: Record<string, unknown>;
    };
    assert: { assertMatrix: MatrixEntry[] };
    upload: { target: string; outputDir: string };
  };
};

const matrix = config.ci.assert.assertMatrix;

function limitsFor(url: string, auditKey: string): Assertion[] {
  return matrix
    .filter((entry) => new RegExp(entry.matchingUrlPattern).test(url))
    .flatMap((entry) =>
      entry.assertions[auditKey] ? [entry.assertions[auditKey]] : [],
    );
}

const home = "https://sereno.finance/";
const meter = "https://sereno.finance/medidor";

describe("lighthouserc.json", () => {
  it("collects five runs and aggregates the median run", () => {
    expect(config.ci.collect.numberOfRuns).toBe(5);
    for (const entry of matrix)
      expect(entry.aggregationMethod).toBe("median-run");
  });

  it("keeps reports private and the bypass secret out of the settings", () => {
    expect(config.ci.upload.target).toBe("filesystem");
    expect(config.ci.upload.outputDir).toBeTruthy();
    expect(config.ci.collect.settings?.extraHeaders).toBeUndefined();
    const packageDir = fileURLToPath(new URL(".", import.meta.url));
    expect(
      existsSync(join(packageDir, config.ci.collect.puppeteerScript)),
    ).toBe(true);
  });

  it("fails above the LCP error budget and warns above the LCP warn budget", () => {
    for (const url of [home, meter])
      expect(limitsFor(url, "largest-contentful-paint")).toEqual(
        expect.arrayContaining([
          ["error", { maxNumericValue: BUDGETS.lcpErrorMs }],
          ["warn", { maxNumericValue: BUDGETS.lcpWarnMs }],
        ]),
      );
  });

  it("matches every other budget on every route", () => {
    const expected: Record<string, number> = {
      "cumulative-layout-shift": BUDGETS.cls,
      "total-blocking-time": BUDGETS.tbtMs,
      "resource-summary:total:size": BUDGETS.totalBytes,
      "resource-summary:third-party:count": BUDGETS.thirdPartyHosts,
    };
    for (const url of [home, meter])
      for (const [key, limit] of Object.entries(expected))
        expect(limitsFor(url, key)).toEqual([
          ["error", { maxNumericValue: limit }],
        ]);
  });

  it("applies exactly one script budget per route", () => {
    expect(limitsFor(home, "resource-summary:script:size")).toEqual([
      ["error", { maxNumericValue: BUDGETS.scriptBytesByRoute["/"] }],
    ]);
    expect(limitsFor(meter, "resource-summary:script:size")).toEqual([
      ["error", { maxNumericValue: BUDGETS.scriptBytesByRoute["/medidor"] }],
    ]);
    expect(
      limitsFor("https://sereno.finance/otra", "resource-summary:script:size"),
    ).toEqual([["error", { maxNumericValue: BUDGETS.defaultScriptBytes }]]);
  });
});
