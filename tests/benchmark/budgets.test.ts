import { describe, expect, it } from "vitest";
import { BUDGETS, checkBudgets } from "./budgets";
import type { PageMetrics } from "./types";

const light: PageMetrics = {
  url: "https://example.test/",
  route: "/",
  profile: "mobile",
  lcp: 1800,
  cls: 0.01,
  inp: null,
  tbt: 50,
  jsBytes: 40000,
  firstPartyJsBytes: 40000,
  totalBytes: 200000,
  thirdPartyHosts: ["a.example"],
  longTasks: 0,
  heroLongTasks: 0,
  networkIdle: true,
};

const metrics = (over: Partial<PageMetrics> = {}): PageMetrics => ({
  ...light,
  ...over,
});

describe("checkBudgets", () => {
  it("light page passes", () => {
    expect(checkBudgets(light)).toEqual([]);
  });

  it("heavy page fails script and total budgets", () => {
    const violations = checkBudgets(
      metrics({ jsBytes: 40000 + 524288, totalBytes: 600000 }),
    );
    expect(violations).toContainEqual(
      expect.objectContaining({
        metric: "jsBytes",
        limit: BUDGETS.scriptBytesByRoute["/"],
        severity: "error",
      }),
    );
    expect(violations).toContainEqual(
      expect.objectContaining({
        metric: "totalBytes",
        limit: BUDGETS.totalBytes,
        severity: "error",
      }),
    );
  });

  it("route budget is read per route with a default for unknown routes", () => {
    const hasJs = (m: PageMetrics) =>
      checkBudgets(m).some((v) => v.metric === "jsBytes");
    for (const route of ["/", "/medidor"]) {
      const limit = BUDGETS.scriptBytesByRoute[route];
      expect(hasJs(metrics({ jsBytes: limit, route }))).toBe(false);
      expect(hasJs(metrics({ jsBytes: limit + 1, route }))).toBe(true);
    }
    const fallback = BUDGETS.defaultScriptBytes;
    expect(BUDGETS.scriptBytesByRoute["/unknown"]).toBeUndefined();
    expect(hasJs(metrics({ jsBytes: fallback, route: "/unknown" }))).toBe(
      false,
    );
    expect(hasJs(metrics({ jsBytes: fallback + 1, route: "/unknown" }))).toBe(
      true,
    );
  });

  it("lcp between 2000 and 2500 warns, above 2500 errors", () => {
    expect(checkBudgets(metrics({ lcp: 2200 }))).toContainEqual(
      expect.objectContaining({ metric: "lcp", severity: "warn" }),
    );
    expect(checkBudgets(metrics({ lcp: 2600 }))).toContainEqual(
      expect.objectContaining({ metric: "lcp", severity: "error" }),
    );
  });

  it("null metrics never violate nor pass silently", () => {
    const violations = checkBudgets(
      metrics({ lcp: null, cls: null, inp: null, tbt: null }),
    );
    expect(violations.some((v) => v.metric === "lcp")).toBe(false);
    expect(violations).toEqual([]);
  });

  it("fourth third-party host fails", () => {
    const violations = checkBudgets(
      metrics({
        thirdPartyHosts: ["a.example", "b.example", "c.example", "d.example"],
      }),
    );
    expect(violations).toContainEqual({
      metric: "thirdPartyHostCount",
      limit: 3,
      actual: 4,
      severity: "error",
    });
  });
});
