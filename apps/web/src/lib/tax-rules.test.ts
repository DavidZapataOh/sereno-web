import { readFileSync } from "node:fs";
import { expect, test } from "vitest";
import {
  FILING_THRESHOLD,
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
    73_324_000,
    15_724_000,
    false,
  ]);
  expect(formatPercent(t.progress)).toBe("79%");
});

test("the limit is the one of the tax engine", () => {
  const receipts = new URL(
    "../../../../crates/fiscal/tests/receipts/filing-1.json",
    import.meta.url,
  );
  const [{ receipt }] = JSON.parse(readFileSync(receipts, "utf8"));
  const { limits } = receipt.answer["filing@1"];
  const income = limits.find(
    ({ name }: { name: string }) => name === "filing_income",
  );
  expect(income.limit).toEqual({
    amount_minor: String(FILING_THRESHOLD * 100),
    currency: "COP",
  });
});

test("formatCop", () => expect(formatCop(557_300)).toBe("$557.300"));

test("contribution base floors at one SMMLV and caps at 25", () => {
  expect(socialSecurityContribution(0).ibc).toBe(SMMLV_2026);
  expect(socialSecurityContribution(1_000_000_000).ibc).toBe(25 * SMMLV_2026);
});
