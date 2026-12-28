import { expect, test } from "vitest";
import { answer } from "../../test/engine";
import { estimate, filingLimits, yearOf } from "./estimate";
import { sampleBindings } from "./rive-bindings";

const MINIMUM_WAGE = 1_750_905;

test("the sample income", () => {
  expect(estimate(answer, 2026, 4_800_000)).toEqual({
    year: 2026,
    income: 4_800_000,
    required: true,
    base: {
      amount: 1_920_000,
      rate: 400_000,
      minimum: MINIMUM_WAGE,
      maximum: 25 * MINIMUM_WAGE,
    },
    health: { rate: 125_000, amount: 240_000 },
    pension: { rate: 160_000, amount: 307_200 },
    solidarity: 0,
    risk: { rate: 5_220, amount: 10_100 },
    total: 557_300,
    uvt: 52_374,
    filing: {
      year: 2026,
      annualIncome: 57_600_000,
      uvt: 1_400,
      limit: 73_324_000,
      progress: 57_600_000 / 73_324_000,
      remaining: 15_724_000,
      exceeded: false,
    },
  });
});

test("under one minimum wage nobody has to contribute", () => {
  expect(estimate(answer, 2026, MINIMUM_WAGE - 1).required).toBe(false);
  expect(estimate(answer, 2026, MINIMUM_WAGE).required).toBe(true);
});

test("who is exempt from pension pays neither it nor its funds", () => {
  const income = 20_000_000;
  // Each fund is rounded by itself: half a percent of 8.000.000.
  expect(estimate(answer, 2026, income).solidarity).toBe(80_000);
  for (const why of ["pensioner", "qualified", "age"] as const) {
    const exempt = estimate(answer, 2026, income, why);
    expect([exempt.pension, exempt.solidarity]).toEqual([null, 0]);
    expect(exempt.total).toBe(1_000_000 + 41_800);
  }
});

test("the parts add up to the total up to the largest income the meter takes", () => {
  for (const income of [1, 9_999_999, 74_413_463, 9_999_999_999]) {
    const e = estimate(answer, 2026, income);
    const parts = [e.health, e.pension, e.risk].map((c) => c?.amount ?? 0);
    expect(parts.reduce((a, b) => a + b, e.solidarity)).toBe(e.total);
  }
});

test("the limits for filing are the pesos that the law rounds", () => {
  const { uvt, limits } = filingLimits(answer);
  expect(uvt).toBe(52_374);
  expect(Object.entries(limits).map(([k, l]) => [k, l.uvt, l.amount])).toEqual([
    ["filing_equity", 4_500, 235_683_000],
    ["filing_income", 1_400, 73_324_000],
    ["filing_card_spending", 1_400, 73_324_000],
    ["filing_purchases", 1_400, 73_324_000],
    ["filing_deposits", 1_400, 73_324_000],
  ]);
});

test("every scene reads the figures of the sample", () => {
  const { hero, split, chat } = sampleBindings(
    estimate(answer, 2026, 4_800_000),
  );
  expect(hero).toEqual({
    strings: {
      contribution: "$557.300",
      breakdown: "Salud $240.000 · Pensión $307.200 · ARL $10.100",
      progressText: "79%",
      remaining: "Te faltan $15.724.000",
      source: "UVT 2026 = $52.374",
    },
    numbers: { progress: 57_600_000 / 73_324_000 },
  });
  expect(split.strings).toEqual({
    total: "$4.800.000",
    yours: "$3.642.700",
    contribution: "$557.300",
    tax: "$300.000",
    goal: "$300.000",
  });
  expect(chat.strings).toMatchObject({
    earned: "$3.942.700",
    goalSaved: "$2.100.000",
    goalPercent: "26%",
    goalDate: "julio de 2028",
  });
});

test("the rules of 2027 hold from its first minute in Colombia", () => {
  expect(yearOf(new Date("2027-01-01T04:59:59Z"))).toBe(2026);
  expect(yearOf(new Date("2027-01-01T05:00:00Z"))).toBe(2027);
});

test("a month of 2027 has its minimum wage and its health by brackets", () => {
  const low = estimate(answer, 2027, 4_800_000);
  expect(low.base.amount).toBe(1_927_746);
  expect([low.health.amount, low.total]).toEqual([241_000, 559_600]);
  expect(estimate(answer, 2027, 20_000_000).health.rate).toBe(135_000);
  // Until the UVT of 2027 is set.
  expect(low.filing.year).toBe(2026);
});
