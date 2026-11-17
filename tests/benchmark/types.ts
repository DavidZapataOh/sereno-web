export type PageMetrics = {
  url: string;
  route: string;
  profile: "mobile" | "tablet" | "desktop";
  lcp: number | null;
  cls: number | null;
  inp: number | null;
  tbt: number | null;
  jsBytes: number;
  firstPartyJsBytes: number;
  totalBytes: number;
  thirdPartyHosts: string[];
  longTasks: number;
  heroLongTasks: number;
  networkIdle: boolean;
};

export type Severity = "error" | "warn";

export type BudgetViolation = {
  metric: keyof PageMetrics | "thirdPartyHostCount";
  limit: number;
  actual: number;
  severity: Severity;
};
