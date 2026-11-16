import { PAYMENT_SPLIT } from "@/components/Split";
import { SAMPLE, UVT_2026, formatCop, formatPercent } from "./tax-rules";

/** View-model values for the Rive scenes: computed from the tax rules, never typed into the .riv. */
type Bindings<S extends string, N extends string> = {
  strings: Record<S, string>;
  numbers: Record<N, number>;
};

const { contribution, threshold } = SAMPLE;

export const heroBindings: Bindings<
  "contribution" | "breakdown" | "progressText" | "remaining" | "source",
  "progress"
> = {
  strings: {
    contribution: formatCop(contribution.total),
    breakdown: `Salud ${formatCop(contribution.health)} · Pensión ${formatCop(contribution.pension)} · ARL ${formatCop(contribution.arl)}`,
    progressText: formatPercent(threshold.progress),
    remaining: `Te faltan ${formatCop(threshold.remaining)}`,
    source: `UVT 2026 = ${formatCop(UVT_2026)}`,
  },
  numbers: { progress: threshold.progress },
};

/** `progress` follows the scroll at runtime. */
export const splitBindings: Bindings<
  "total" | "yours" | "contribution" | "tax" | "goal",
  "progress"
> = {
  strings: {
    total: formatCop(SAMPLE.income),
    yours: formatCop(PAYMENT_SPLIT.yours),
    contribution: formatCop(PAYMENT_SPLIT.contribution),
    tax: formatCop(PAYMENT_SPLIT.tax),
    goal: formatCop(PAYMENT_SPLIT.goal),
  },
  numbers: { progress: 0 },
};

/** Sample goal: the monthly set-aside from the split, seven months in a row, towards a motorbike. */
const GOAL = { total: 8_000_000, monthly: PAYMENT_SPLIT.goal, months: 7 };
const goalSaved = GOAL.monthly * GOAL.months;
const MONTH_NAMES = [
  "enero",
  "febrero",
  "marzo",
  "abril",
  "mayo",
  "junio",
  "julio",
  "agosto",
  "septiembre",
  "octubre",
  "noviembre",
  "diciembre",
];

/** Month the goal is reached at the same pace, counting from November 2026. */
function goalDate() {
  const remaining = Math.ceil((GOAL.total - goalSaved) / GOAL.monthly);
  const m = 10 + remaining;
  return `${MONTH_NAMES[m % 12]} de ${2026 + Math.floor(m / 12)}`;
}

/** `question` starts blank (-1); the page then sets 0, 1 or 2. */
export const chatBindings: Bindings<
  | "income"
  | "contribution"
  | "health"
  | "pension"
  | "arl"
  | "tax"
  | "earned"
  | "goalMonthly"
  | "goalSaved"
  | "goalTotal"
  | "goalPercent"
  | "goalDate",
  "question" | "goalProgress"
> = {
  strings: {
    income: formatCop(SAMPLE.income),
    contribution: formatCop(contribution.total),
    health: formatCop(contribution.health),
    pension: formatCop(contribution.pension),
    arl: formatCop(contribution.arl),
    tax: formatCop(PAYMENT_SPLIT.tax),
    earned: formatCop(SAMPLE.income - contribution.total - PAYMENT_SPLIT.tax),
    goalMonthly: formatCop(GOAL.monthly),
    goalSaved: formatCop(goalSaved),
    goalTotal: formatCop(GOAL.total),
    goalPercent: formatPercent(goalSaved / GOAL.total),
    goalDate: goalDate(),
  },
  numbers: { question: -1, goalProgress: goalSaved / GOAL.total },
};
