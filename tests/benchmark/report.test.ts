import { describe, expect, it } from "vitest";
import { BUDGETS } from "./budgets";
import type { CruxResult } from "./crux";
import { compare, renderMarkdown, stability } from "./report";
import type { FlowResult } from "./run-store";
import type { PageMetrics } from "./types";

const base: PageMetrics = {
  url: "https://example.test/",
  route: "/",
  profile: "mobile",
  lcp: 1800,
  cls: 0.01,
  inp: 100,
  tbt: 50,
  jsBytes: 40000,
  firstPartyJsBytes: 40000,
  totalBytes: 200000,
  thirdPartyHosts: [],
  longTasks: 0,
  heroLongTasks: 0,
  networkIdle: true,
};

const result = (
  targetId: string,
  over: Partial<PageMetrics> = {},
  extra: Partial<FlowResult> = {},
): FlowResult => ({
  targetId,
  flow: "home",
  profile: "mobile",
  status: "ok",
  method: "playwright",
  metrics: { ...base, ...over },
  screenshots: [],
  consentAccepted: false,
  ...extra,
});

const lcpRow = (t: ReturnType<typeof compare>) =>
  t.rows.find((r) => r.metric === "lcp");

describe("compare", () => {
  it("worse when sereno lcp exceeds best rival", () => {
    const t = compare(
      [result("sereno", { lcp: 2400 })],
      { a: [result("a", { lcp: 1800 })], b: [result("b", { lcp: 3000 })] },
      [],
    );
    expect(lcpRow(t)).toMatchObject({
      verdict: "worse",
      sereno: 2400,
      best: { targetId: "a", value: 1800 },
    });
  });

  it("null is n/a, never better", () => {
    const t = compare(
      [result("sereno", { inp: null })],
      { a: [result("a", { inp: 300 })] },
      [],
    );
    expect(t.rows.find((r) => r.metric === "inp")?.verdict).toBe("n/a");
  });

  it("null rival values are skipped and all-null is n/a", () => {
    const t = compare(
      [result("sereno", { tbt: 10 })],
      { a: [result("a", { tbt: null })] },
      [],
    );
    expect(t.rows.find((r) => r.metric === "tbt")).toMatchObject({
      verdict: "n/a",
      best: null,
    });
  });

  it("within 5% is equal", () => {
    const t = compare(
      [result("sereno", { lcp: 1850 })],
      { a: [result("a", { lcp: 1800 })] },
      [],
    );
    expect(lcpRow(t)?.verdict).toBe("equal");
  });

  it("clearly lower is better", () => {
    const t = compare(
      [result("sereno", { lcp: 1000 })],
      { a: [result("a", { lcp: 1800 })] },
      [],
    );
    expect(lcpRow(t)?.verdict).toBe("better");
  });

  it("repeated sereno runs that differ over 15% are unstable", () => {
    const t = compare(
      [result("sereno", { lcp: 1000 }), result("sereno", { lcp: 1300 })],
      { a: [result("a", { lcp: 1800 })] },
      [],
    );
    expect(lcpRow(t)?.verdict).toBe("unstable");
  });

  it("worse wins over unstable, unstable over better", () => {
    const rivals = { a: [result("a", { lcp: 1800 })] };
    const worse = compare(
      [result("sereno", { lcp: 2400 }), result("sereno", { lcp: 3000 })],
      rivals,
      [],
    );
    expect(lcpRow(worse)?.verdict).toBe("worse");
    const better = compare(
      [result("sereno", { lcp: 1000 }), result("sereno", { lcp: 1300 })],
      rivals,
      [],
    );
    expect(lcpRow(better)?.verdict).toBe("unstable");
  });

  it("rival-only and all-blocked sereno flows still emit n/a rows", () => {
    const t = compare(
      [
        {
          ...result("sereno"),
          flow: "pricing",
          status: "blocked",
          metrics: undefined,
        },
      ],
      { a: [result("a"), { ...result("a"), flow: "pricing" }] },
      [],
    );
    for (const flow of ["home", "pricing"]) {
      const rows = t.rows.filter((r) => r.flow === flow);
      expect(rows.length).toBeGreaterThan(0);
      expect(rows.every((r) => r.sereno === null && r.verdict === "n/a")).toBe(
        true,
      );
    }
  });

  it("budget violations included", () => {
    const t = compare(
      [result("sereno", { jsBytes: BUDGETS.defaultScriptBytes + 1 })],
      {},
      [],
    );
    expect(t.budgetViolations).toContainEqual(
      expect.objectContaining({ metric: "jsBytes", flow: "home" }),
    );
  });

  it("blocked and errored results are listed with method and error", () => {
    const t = compare(
      [result("sereno")],
      {
        a: [
          {
            ...result("a"),
            status: "blocked",
            method: "craft",
            metrics: undefined,
            error: "challenge",
          },
        ],
      },
      [],
    );
    expect(t.blocked).toEqual([
      expect.objectContaining({
        targetId: "a",
        method: "craft",
        error: "challenge",
      }),
    ]);
    expect(lcpRow(t)?.best).toBeNull();
  });

  it("axe violation count is compared, lower is better", () => {
    const withAxe = (n: number, id: string) =>
      result(
        id,
        {},
        {
          a11y: {
            violations: Array.from({ length: n }, (_, i) => ({
              id: `r${i}`,
              impact: "minor" as const,
              nodes: 1,
            })),
          },
        },
      );
    const t = compare([withAxe(0, "sereno")], { a: [withAxe(3, "a")] }, []);
    expect(t.rows.find((r) => r.metric === "axeViolations")).toMatchObject({
      sereno: 0,
      verdict: "better",
    });
  });
});

describe("stability", () => {
  it("flags >10% lcp drift", () => {
    expect(
      stability([result("s", { lcp: 2000 })], [result("s", { lcp: 2300 })]),
    ).toEqual({ sameRows: true, lcpMaxDeltaPct: 15 });
  });

  it("different row sets are not sameRows", () => {
    expect(stability([result("s")], [result("s"), result("t")]).sameRows).toBe(
      false,
    );
  });
});

describe("renderMarkdown", () => {
  const meta = {
    runId: "run-1",
    date: "2026-11-16",
    egress: "Bogota residential",
    serenoUrl: "https://preview.example",
  };
  const field: CruxResult[] = [
    { origin: "https://a.example", status: "no-data" },
    {
      origin: "https://b.example",
      status: "ok",
      collectionPeriod: { first: "2026-10-01", last: "2026-10-28" },
      p75: { lcp: 2100, inp: null, cls: 0.02 },
    },
  ];
  const table = compare(
    [result("sereno", { jsBytes: BUDGETS.defaultScriptBytes + 1 })],
    {
      a: [
        result("a", { lcp: 1500 }, { consentAccepted: true }),
        {
          ...result("a"),
          flow: "pricing",
          status: "error",
          method: "playwright",
          metrics: undefined,
          error: "timeout",
        },
      ],
    },
    field,
  );
  const md = renderMarkdown(table, meta);

  it("markdown sections", () => {
    const heads = [
      "## Summary",
      "## Budgets",
      "## Lab (mobile, slow 4G, 4x CPU)",
      "## Accessibility (axe, WCAG 2.2 AA)",
      "## Flows",
      "## Field data (CrUX p75, PHONE, 28 days)",
      "## Blocked or alternate method",
      "## Method",
    ];
    const at = heads.map((h) => md.indexOf(h));
    expect(at.every((i) => i >= 0)).toBe(true);
    expect([...at].sort((x, y) => x - y)).toEqual(at);
    const method = md.slice(at[7]);
    for (const s of [
      meta.egress,
      meta.date,
      "mobile",
      "tablet",
      "desktop",
      "150 ms",
      "1638.4",
      "Lighthouse",
    ])
      expect(method).toContain(s);
  });

  it("escapes pipes and newlines in cells", () => {
    const t = compare(
      [],
      {
        a: [
          {
            ...result("a"),
            status: "error",
            metrics: undefined,
            error: `line1\nfoo | bar ${"x".repeat(300)}`,
          },
        ],
      },
      [],
    );
    const out = renderMarkdown(t, meta);
    const row = out.split("\n").find((l) => l.includes("line1")) ?? "";
    expect(row).toContain("line1 foo \\| bar");
    expect(row).toContain("…");
    expect(row.length).toBeLessThan(300);
  });

  it("strips terminal color codes from cells", () => {
    const t = compare(
      [],
      {
        a: [
          {
            ...result("a"),
            status: "error",
            metrics: undefined,
            error: "\u001b[2m- taking page screenshot\u001b[22m",
          },
        ],
      },
      [],
    );
    const out = renderMarkdown(t, meta);
    expect(out).toContain("- taking page screenshot");
    expect(out).not.toContain("\u001b");
  });

  it("field section says when CrUX was not queried", () => {
    const out = renderMarkdown(compare([], {}, null), meta);
    const section = out.slice(out.indexOf("## Field data"));
    expect(section).toContain("CRUX_API_KEY not set");
  });

  it("no field data is stated", () => {
    expect(md).toContain("no field data");
    expect(md).toContain("n/a");
  });

  it("shows consent, network idle, and blocked errors", () => {
    expect(md).toMatch(/\| a \| home \| mobile \| ok \| playwright[^\n]*yes/);
    expect(md).toContain("timeout");
  });
});
