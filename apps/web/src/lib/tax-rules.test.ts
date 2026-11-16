import { expect, test } from "vitest";
import {
  SMMLV_2026,
  filingThreshold,
  formatCop,
  formatPercent,
  socialSecurityContribution,
} from "./tax-rules";

test("socialSecurityContribution for the sample income", () => {
  expect(socialSecurityContribution(4_800_000)).toEqual({
    income: 4_800_000,
    ibc: 1_920_000,
    health: 240_000,
    pension: 307_200,
    arl: 10_100,
    solidarity: 0,
    total: 557_300,
  });
});

test("filingThreshold for the sample income", () => {
  const t = filingThreshold(4_800_000);
  expect([t.annualIncome, t.threshold, t.remaining, t.exceeded]).toEqual([
    57_600_000,
    73_323_600,
    15_723_600,
    false,
  ]);
  expect(formatPercent(t.progress)).toBe("79%");
});

test("formatCop", () => expect(formatCop(557_300)).toBe("$557.300"));

test("contribution base floors at one SMMLV and caps at 25", () => {
  expect(socialSecurityContribution(0).ibc).toBe(SMMLV_2026);
  expect(socialSecurityContribution(1_000_000_000).ibc).toBe(25 * SMMLV_2026);
});
