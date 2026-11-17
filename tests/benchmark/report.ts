import { stripVTControlCharacters } from "node:util";
import type { CruxResult } from "./crux";
import { checkBudgets } from "./budgets";
import type { FlowResult } from "./run-store";
import type { FlowId } from "./targets";
import type { BudgetViolation } from "./types";

export type Verdict = "better" | "equal" | "worse" | "n/a" | "unstable";

export type Row = {
  flow: FlowId;
  profile: string;
  metric: string;
  sereno: number | null;
  best: { targetId: string; value: number } | null;
  verdict: Verdict;
};

export type FlowSummary = {
  targetId: string;
  flow: FlowId;
  profile: string;
  status: FlowResult["status"];
  method: FlowResult["method"];
  flowMs: number | null;
  consentAccepted: boolean;
  networkIdle: boolean | null;
};

export type ComparisonTable = {
  rows: Row[];
  budgetViolations: (BudgetViolation & { flow: FlowId; profile: string })[];
  blocked: {
    targetId: string;
    flow: FlowId;
    profile: string;
    status: "blocked" | "error";
    method: string;
    error?: string;
  }[];
  flows: FlowSummary[];
  /** null when CrUX was not queried. */
  field: CruxResult[] | null;
};

const EQUAL_TOLERANCE = 0.05;
const UNSTABLE_PCT = 15;

const METRICS: { name: string; read: (r: FlowResult) => number | null }[] = [
  { name: "lcp", read: (r) => r.metrics?.lcp ?? null },
  { name: "cls", read: (r) => r.metrics?.cls ?? null },
  { name: "inp", read: (r) => r.metrics?.inp ?? null },
  { name: "tbt", read: (r) => r.metrics?.tbt ?? null },
  { name: "jsBytes", read: (r) => r.metrics?.jsBytes ?? null },
  { name: "totalBytes", read: (r) => r.metrics?.totalBytes ?? null },
  { name: "axeViolations", read: (r) => r.a11y?.violations.length ?? null },
];

const keyOf = (r: Pick<FlowResult, "flow" | "profile">) =>
  `${r.flow}|${r.profile}`;

function median(values: number[]): number {
  const s = [...values].sort((a, b) => a - b);
  const mid = s.length >> 1;
  return s.length % 2 ? s[mid] : (s[mid - 1] + s[mid]) / 2;
}

function aggregate(
  runs: FlowResult[],
  read: (r: FlowResult) => number | null,
): number | null {
  const values = runs.flatMap((r) => {
    const v = r.status === "ok" ? read(r) : null;
    return v === null ? [] : [v];
  });
  return values.length ? median(values) : null;
}

function spreadPct(values: number[]): number {
  if (values.length < 2) return 0;
  const min = Math.min(...values);
  const max = Math.max(...values);
  return min === 0 ? (max === 0 ? 0 : Infinity) : ((max - min) / min) * 100;
}

function verdictFor(sereno: number | null, best: number | null): Verdict {
  if (sereno === null || best === null) return "n/a";
  if (sereno === best) return "equal";
  if (best === 0) return "worse";
  if (Math.abs(sereno - best) / best <= EQUAL_TOLERANCE) return "equal";
  return sereno < best ? "better" : "worse";
}

function worseOrElse(verdict: Verdict, unstable: boolean): Verdict {
  return verdict !== "worse" && unstable ? "unstable" : verdict;
}

function groupBy(results: FlowResult[]): Map<string, FlowResult[]> {
  const groups = new Map<string, FlowResult[]>();
  for (const r of results) {
    const k = keyOf(r);
    groups.set(k, [...(groups.get(k) ?? []), r]);
  }
  return groups;
}

export function compare(
  sereno: FlowResult[],
  rivals: Record<string, FlowResult[]>,
  field: CruxResult[] | null,
): ComparisonTable {
  const rivalGroups = Object.entries(rivals).map(
    ([targetId, runs]) => [targetId, groupBy(runs)] as const,
  );
  const rows: Row[] = [];
  const serenoGroups = groupBy(sereno);
  const keys = new Set([
    ...serenoGroups.keys(),
    ...rivalGroups.flatMap(([, groups]) => [...groups.keys()]),
  ]);
  for (const key of keys) {
    const runs = serenoGroups.get(key) ?? [];
    const [flow, profile] = key.split("|") as [FlowId, string];
    for (const { name, read } of METRICS) {
      const value = aggregate(runs, read);
      let best: Row["best"] = null;
      for (const [targetId, groups] of rivalGroups) {
        const v = aggregate(groups.get(key) ?? [], read);
        if (v !== null && (best === null || v < best.value))
          best = { targetId, value: v };
      }
      const lcpRuns = runs.flatMap((r) =>
        r.status === "ok" && r.metrics?.lcp != null ? [r.metrics.lcp] : [],
      );
      const unstable = name === "lcp" && spreadPct(lcpRuns) > UNSTABLE_PCT;
      rows.push({
        flow,
        profile,
        metric: name,
        sereno: value,
        best,
        verdict: worseOrElse(verdictFor(value, best?.value ?? null), unstable),
      });
    }
  }

  const all = [...sereno, ...Object.values(rivals).flat()];
  return {
    rows,
    budgetViolations: sereno.flatMap((r) =>
      r.status === "ok" && r.metrics
        ? checkBudgets(r.metrics).map((v) => ({
            ...v,
            flow: r.flow,
            profile: r.profile,
          }))
        : [],
    ),
    blocked: all.flatMap((r) =>
      r.status === "ok"
        ? []
        : [
            {
              targetId: r.targetId,
              flow: r.flow,
              profile: r.profile,
              status: r.status,
              method: r.method,
              error: r.error,
            },
          ],
    ),
    flows: all.map((r) => ({
      targetId: r.targetId,
      flow: r.flow,
      profile: r.profile,
      status: r.status,
      method: r.method,
      flowMs: r.flowMs ?? null,
      consentAccepted: r.consentAccepted,
      networkIdle: r.metrics?.networkIdle ?? null,
    })),
    field,
  };
}

export function stability(
  a: FlowResult[],
  b: FlowResult[],
): { sameRows: boolean; lcpMaxDeltaPct: number } {
  const id = (r: FlowResult) => `${r.targetId}|${keyOf(r)}`;
  const ids = (rs: FlowResult[]) => [...new Set(rs.map(id))].sort();
  const bById = new Map(b.map((r) => [id(r), r]));
  const sameRows = JSON.stringify(ids(a)) === JSON.stringify(ids(b));
  let max = 0;
  for (const r of a) {
    const other = bById.get(id(r));
    const x = r.metrics?.lcp;
    const y = other?.metrics?.lcp;
    if (x == null || y == null) continue;
    max = Math.max(max, spreadPct([x, y]));
  }
  return { sameRows, lcpMaxDeltaPct: Math.round(max * 100) / 100 };
}

const num = (v: number | null, metric: string): string =>
  v === null
    ? "n/a"
    : String(
        metric === "cls"
          ? Math.round(v * 1000) / 1000
          : Math.round(v * 10) / 10,
      );

const unit = (metric: string): string =>
  ({
    lcp: "ms",
    inp: "ms",
    tbt: "ms",
    jsBytes: "B",
    totalBytes: "B",
    cls: "",
    axeViolations: "",
  })[metric] ?? "";

const MAX_CELL = 200;

function cell(value: string): string {
  const flat = stripVTControlCharacters(value)
    .replace(/\s+/g, " ")
    .trim()
    .replaceAll("|", "\\|");
  return flat.length > MAX_CELL ? `${flat.slice(0, MAX_CELL - 1)}…` : flat;
}

function table(headers: string[], rows: string[][]): string {
  if (!rows.length) return "_None._\n";
  const line = (cells: string[]) => `| ${cells.map(cell).join(" | ")} |`;
  return [
    line(headers),
    line(headers.map(() => "---")),
    ...rows.map(line),
    "",
  ].join("\n");
}

const rowCells = (r: Row): string[] => [
  r.flow,
  r.profile,
  `${r.metric}${unit(r.metric) ? ` (${unit(r.metric)})` : ""}`,
  num(r.sereno, r.metric),
  r.best ? `${num(r.best.value, r.metric)} (${r.best.targetId})` : "n/a",
  r.verdict,
];
const ROW_HEADERS = [
  "Flow",
  "Profile",
  "Metric",
  "Sereno",
  "Best rival",
  "Verdict",
];

const yesNo = (v: boolean | null) => (v === null ? "n/a" : v ? "yes" : "no");

export function renderMarkdown(
  t: ComparisonTable,
  meta: { runId: string; date: string; egress: string; serenoUrl: string },
): string {
  const lab = t.rows.filter((r) => r.metric !== "axeViolations");
  const axe = t.rows.filter((r) => r.metric === "axeViolations");
  const counts = (["better", "equal", "worse", "unstable", "n/a"] as const).map(
    (v) => `${v}: ${t.rows.filter((r) => r.verdict === v).length}`,
  );
  const worse = t.rows.filter((r) => r.verdict === "worse");

  const sections = [
    `# Benchmark ${meta.runId}`,
    [
      "## Summary",
      "",
      counts.join(" · "),
      "",
      worse.length
        ? table(ROW_HEADERS, worse.map(rowCells))
        : "No metric where Sereno is worse than the best rival.\n",
    ].join("\n"),
    [
      "## Budgets",
      "",
      table(
        ["Flow", "Profile", "Metric", "Limit", "Actual", "Severity"],
        t.budgetViolations.map((v) => [
          v.flow,
          v.profile,
          v.metric,
          String(v.limit),
          String(v.actual),
          v.severity,
        ]),
      ),
    ].join("\n"),
    [
      "## Lab (mobile, slow 4G, 4x CPU)",
      "",
      table(ROW_HEADERS, lab.map(rowCells)),
    ].join("\n"),
    [
      "## Accessibility (axe, WCAG 2.2 AA)",
      "",
      table(ROW_HEADERS, axe.map(rowCells)),
    ].join("\n"),
    [
      "## Flows",
      "",
      table(
        [
          "Target",
          "Flow",
          "Profile",
          "Status",
          "Method",
          "Flow ms",
          "Consent accepted",
          "Network idle",
        ],
        t.flows.map((f) => [
          f.targetId,
          f.flow,
          f.profile,
          f.status,
          f.method,
          f.flowMs === null ? "n/a" : String(Math.round(f.flowMs)),
          yesNo(f.consentAccepted),
          yesNo(f.networkIdle),
        ]),
      ),
    ].join("\n"),
    [
      "## Field data (CrUX p75, PHONE, 28 days)",
      "",
      t.field === null
        ? "CRUX_API_KEY not set.\n"
        : table(
            ["Origin", "LCP (ms)", "INP (ms)", "CLS", "Period"],
            t.field.map((c) =>
              c.status === "ok"
                ? [
                    c.origin,
                    num(c.p75.lcp, "lcp"),
                    num(c.p75.inp, "inp"),
                    num(c.p75.cls, "cls"),
                    `${c.collectionPeriod.first} to ${c.collectionPeriod.last}`,
                  ]
                : [
                    c.origin,
                    "no field data",
                    "no field data",
                    "no field data",
                    "n/a",
                  ],
            ),
          ),
    ].join("\n"),
    [
      "## Blocked or alternate method",
      "",
      table(
        ["Target", "Flow", "Profile", "Status", "Method", "Error"],
        t.blocked.map((b) => [
          b.targetId,
          b.flow,
          b.profile,
          b.status,
          b.method,
          b.error ?? "n/a",
        ]),
      ),
    ].join("\n"),
    [
      "## Method",
      "",
      `- Run: ${meta.runId}, ${meta.date}`,
      `- Sereno URL: ${meta.serenoUrl}`,
      `- Egress: ${meta.egress}`,
      "- Profiles: mobile 390x844 DPR 3, CPU 4x, 150 ms RTT, 1638.4/750 kbps; tablet 768x1024 with the same throttling; desktop 1440x900 unthrottled. Locale es-CO, timezone America/Bogota.",
      "- Lab numbers are Playwright measurements with DevTools throttling (150 ms RTT, 1638.4/750 kbps, CPU 4x). They are not directly comparable with Lighthouse's simulated throttling or with CrUX field data.",
      "- Lower is better for every metric, including axe violations. A difference of 5% or less is equal. Verdicts compare Sereno with the best rival per flow and profile; n/a means Sereno or every rival has no value, and is never better or a pass. unstable means LCP varied more than 15% between Sereno's own runs, and applies only when the verdict is not worse.",
      "- Lab runs measure the public pages without signing in.",
      "- The third-party budget counts distinct hosts here, while Lighthouse CI's third-party budget counts requests.",
      "",
    ].join("\n"),
  ];
  return `${sections.join("\n\n")}\n`;
}
