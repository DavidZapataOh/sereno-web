import { FILING_YEAR, type Engine } from "./estimate";

/** What the page asks, in pesos of the year. Nothing is what was left blank. */
export const FIELDS = [
  "income",
  "deposited",
  "transfers",
  "loans",
  "others",
  "card",
  "purchases",
  "equity",
] as const;
export type Field = (typeof FIELDS)[number];
export type Answers = Record<Field, number | null> & {
  vatResponsible: boolean;
  simpleRegime: boolean;
};

type Money = { amount_minor: string; currency: "COP" };
type Source = { norm: string; article: string; url: string };
type Answer = {
  must_file: boolean;
  limits: {
    name: string;
    amount: Money;
    limit: Money;
    exceeded: boolean;
    source: Source;
  }[];
};

/** Near enough to a limit for a figure written by heart to change the answer. */
const NEAR = 0.9;

const toMoney = (amount: number): Money => ({
  amount_minor: String(amount * 100),
  currency: "COP",
});
const toNumber = (money: Money) => Number(money.amount_minor) / 100;

export type Filing = ReturnType<typeof filing>;

/** Whether somebody must file for the year, and how what they earned differs from what came in. */
export function filing(engine: Engine, answers: Answers) {
  const { vatResponsible, simpleRegime, ...amounts } = answers;
  const of = (field: Field) => amounts[field] ?? 0;
  // Who does not say how much of it was paid into an account is taken to mean all of it.
  const deposited = amounts.deposited ?? of("income");
  const sources = {
    deposited,
    transfers: of("transfers"),
    loans: of("loans"),
    others: of("others"),
  };
  const deposits = Object.values(sources).reduce((sum, part) => sum + part, 0);
  const receipt = engine(
    `co-${FILING_YEAR}`,
    JSON.stringify({
      "filing@1": {
        equity: toMoney(of("equity")),
        income: toMoney(of("income")),
        card_spending: toMoney(of("card")),
        // The law limits the total of purchases, but Oficio DIAN 107301 de 2008 leaves the card out.
        // It counts here, and `maybe` is the answer when that alone decides.
        purchases: toMoney(of("card") + of("purchases")),
        deposits: toMoney(deposits),
        vat_responsible: vatResponsible,
        simple_regime: simpleRegime,
      },
    }),
  );
  const { must_file, limits }: Answer = JSON.parse(receipt).answer["filing@1"];
  const missing = FIELDS.filter(
    (field) => field !== "deposited" && amounts[field] === null,
  );
  const over = limits.filter((limit) => limit.exceeded);
  const onlyByCard =
    !vatResponsible &&
    over.length === 1 &&
    over[0].name === "filing_purchases" &&
    of("purchases") <= toNumber(over[0].limit);
  return {
    verdict: simpleRegime
      ? ("simple" as const)
      : must_file
        ? onlyByCard
          ? ("maybe" as const)
          : ("yes" as const)
        : missing.length
          ? ("unknown" as const)
          : ("no" as const),
    vatResponsible,
    missing,
    earned: of("income"),
    deposits,
    sources,
    limits: limits.map(({ name, amount, limit, exceeded, source }) => ({
      name,
      amount: toNumber(amount),
      limit: toNumber(limit),
      exceeded,
      near: !exceeded && toNumber(amount) >= toNumber(limit) * NEAR,
      source,
    })),
  };
}
