import type { answer } from "@sereno/fiscal";

/** The tax engine, in the browser or on the server. */
export type Engine = typeof answer;

/** Why somebody does not contribute to pension, as the engine names it. */
export type PensionExemption = "pensioner" | "qualified" | "age";

/** The rules the page answers with: those of a month of 2026. */
const PACKAGE = "co-2026";
const MONTH = 11;

type Money = { amount_minor: string; currency: "COP" };
type Contribution = { rate: number; amount: Money };
type Contributions = {
  required: { met: boolean };
  base: {
    amount: Money;
    rate: number;
    minimum: { amount: Money };
    maximum: { amount: Money };
  };
  health: Contribution;
  pension: Contribution | null;
  solidarity_fund: Contribution | null;
  subsistence_fund: Contribution | null;
  risk: { contribution: Contribution };
  total: Money;
};
type Filing = {
  uvt: { amount: Money };
  limits: { name: string; uvt: number; limit: Money; exceeded: boolean }[];
};

const toMoney = (amount: number): Money => ({
  amount_minor: String(amount * 100),
  currency: "COP",
});
const toNumber = (money: Money) => Number(money.amount_minor) / 100;

function ask<T>(engine: Engine, rule: string, facts: object): T {
  const receipt = engine(PACKAGE, JSON.stringify({ [rule]: facts }));
  return JSON.parse(receipt).answer[rule];
}

/** What the law lets somebody have in the year without filing, by the engine's names. */
export function filingLimits(engine: Engine, annualIncome = 0) {
  const none = toMoney(0);
  const { uvt, limits } = ask<Filing>(engine, "filing@1", {
    equity: none,
    income: toMoney(annualIncome),
    card_spending: none,
    purchases: none,
    deposits: none,
    vat_responsible: false,
    simple_regime: false,
  });
  return {
    uvt: toNumber(uvt.amount),
    limits: Object.fromEntries(
      limits.map((l) => [
        l.name,
        { uvt: l.uvt, amount: toNumber(l.limit), exceeded: l.exceeded },
      ]),
    ),
  };
}

export type Estimate = ReturnType<typeof estimate>;

/**
 * What a contractor in risk class I contributes in a month, and how near a year like it is to the
 * income limit for filing.
 */
export function estimate(
  engine: Engine,
  income: number,
  pensionExempt: PensionExemption | null = null,
) {
  const c = ask<Contributions>(engine, "contributions@1", {
    month: MONTH,
    fees: toMoney(income),
    business: [],
    days: 30,
    risk: "I",
    pension_exempt: pensionExempt,
    pension_transition: false,
  });
  const part = ({ rate, amount }: Contribution) => ({
    rate,
    amount: toNumber(amount),
  });
  const funds = [c.solidarity_fund, c.subsistence_fund];
  const annualIncome = income * 12;
  const { uvt, limits } = filingLimits(engine, annualIncome);
  const limit = limits.filing_income;
  return {
    income,
    required: c.required.met,
    base: {
      amount: toNumber(c.base.amount),
      rate: c.base.rate,
      minimum: toNumber(c.base.minimum.amount),
      maximum: toNumber(c.base.maximum.amount),
    },
    health: part(c.health),
    pension: c.pension && part(c.pension),
    solidarity: funds.reduce((sum, f) => sum + (f ? toNumber(f.amount) : 0), 0),
    risk: part(c.risk.contribution),
    total: toNumber(c.total),
    uvt,
    filing: {
      annualIncome,
      uvt: limit.uvt,
      limit: limit.amount,
      progress: Math.min(1, annualIncome / limit.amount),
      remaining: Math.max(0, limit.amount - annualIncome),
      exceeded: limit.exceeded,
    },
  };
}
