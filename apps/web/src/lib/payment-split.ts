import type { Estimate } from "./estimate";

// Sample choices of the user; the contribution comes from the tax engine.
const TAX_SET_ASIDE = 300_000;
const GOAL = 300_000;

export type PaymentSplit = ReturnType<typeof paymentSplit>;

/** Sample payment split, shared by the HTML and Rive versions. */
export function paymentSplit({ income, total }: Estimate) {
  return {
    income,
    yours: income - total - TAX_SET_ASIDE - GOAL,
    contribution: total,
    tax: TAX_SET_ASIDE,
    goal: GOAL,
  };
}
