import { PAYMENT_SPLIT } from "@/components/Split";
import { SAMPLE, UVT_2026, formatCop, formatPercent } from "./tax-rules";

/** View-model values for the Rive scenes: computed from the tax rules, never typed into the .riv. */
type Bindings<S extends string, N extends string> = {
  strings: Record<S, string>;
  numbers: Record<N, number>;
};

/** The part of a Rive view-model instance the bindings write to. */
type ViewModelTarget = {
  string(name: string): { value: string } | null;
  number(name: string): { value: number } | null;
};

/** Writes every binding the scene declares; names the .riv does not have are skipped. */
export function applyBindings(
  vmi: ViewModelTarget,
  { strings, numbers }: Bindings<string, string>,
) {
  for (const [k, v] of Object.entries(strings)) {
    const prop = vmi.string(k);
    if (prop) prop.value = v;
  }
  for (const [k, v] of Object.entries(numbers)) {
    const prop = vmi.number(k);
    if (prop) prop.value = v;
  }
}

const { contribution, threshold } = SAMPLE;

// Figures shown in more than one scene are formatted once so every scene reads the same text.
const income = formatCop(SAMPLE.income);
const contributionTotal = formatCop(contribution.total);
const health = formatCop(contribution.health);
const pension = formatCop(contribution.pension);
const arl = formatCop(contribution.arl);
const tax = formatCop(PAYMENT_SPLIT.tax);
const goal = formatCop(PAYMENT_SPLIT.goal);

export const heroBindings: Bindings<
  "contribution" | "breakdown" | "progressText" | "remaining" | "source",
  "progress"
> = {
  strings: {
    contribution: contributionTotal,
    breakdown: `Salud ${health} · Pensión ${pension} · ARL ${arl}`,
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
    total: income,
    yours: formatCop(PAYMENT_SPLIT.yours),
    contribution: contributionTotal,
    tax,
    goal,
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
    income,
    contribution: contributionTotal,
    health,
    pension,
    arl,
    tax,
    earned: formatCop(SAMPLE.income - contribution.total - PAYMENT_SPLIT.tax),
    goalMonthly: goal,
    goalSaved: formatCop(goalSaved),
    goalTotal: formatCop(GOAL.total),
    goalPercent: formatPercent(goalSaved / GOAL.total),
    goalDate: goalDate(),
  },
  numbers: { question: -1, goalProgress: goalSaved / GOAL.total },
};
