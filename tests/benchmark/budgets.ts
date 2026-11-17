import type { BudgetViolation, PageMetrics, Severity } from "./types";

export const BUDGETS = {
  lcpErrorMs: 2500,
  lcpWarnMs: 2000,
  cls: 0.05,
  tbtMs: 200,
  inpMs: 200,
  scriptBytesByRoute: { "/": 389120, "/medidor": 389120 } as Record<
    string,
    number
  >,
  defaultScriptBytes: 389120,
  totalBytes: 491520,
  thirdPartyHosts: 3,
  heroLongTasks: 0,
} as const;

export function checkBudgets(m: PageMetrics): BudgetViolation[] {
  const violations: BudgetViolation[] = [];
  const over = (
    metric: BudgetViolation["metric"],
    actual: number | null,
    limit: number,
    severity: Severity = "error",
  ) => {
    if (actual !== null && actual > limit)
      violations.push({ metric, limit, actual, severity });
  };

  if (m.lcp !== null && m.lcp > BUDGETS.lcpErrorMs)
    over("lcp", m.lcp, BUDGETS.lcpErrorMs);
  else over("lcp", m.lcp, BUDGETS.lcpWarnMs, "warn");
  over("cls", m.cls, BUDGETS.cls);
  over("tbt", m.tbt, BUDGETS.tbtMs);
  over("inp", m.inp, BUDGETS.inpMs);
  over(
    "jsBytes",
    m.jsBytes,
    BUDGETS.scriptBytesByRoute[m.route] ?? BUDGETS.defaultScriptBytes,
  );
  over("totalBytes", m.totalBytes, BUDGETS.totalBytes);
  over(
    "thirdPartyHostCount",
    m.thirdPartyHosts.length,
    BUDGETS.thirdPartyHosts,
  );
  over("heroLongTasks", m.heroLongTasks, BUDGETS.heroLongTasks);
  return violations;
}
