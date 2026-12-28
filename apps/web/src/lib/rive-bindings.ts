import type { Estimate } from "./estimate";
import { formatCop, formatPercent } from "./format";
import { paymentSplit } from "./payment-split";

/** View-model values for the Rive scenes: computed by the tax engine, never typed into the .riv. */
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

export type HeroBindings = Bindings<
  "contribution" | "breakdown" | "progressText" | "remaining" | "source",
  "progress"
>;

/** `progress` follows the scroll at runtime. */
export type SplitBindings = Bindings<
  "total" | "yours" | "contribution" | "tax" | "goal",
  "progress"
>;

/** `question` starts blank (-1); the page then sets 0, 1 or 2. */
export type ChatBindings = Bindings<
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
>;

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

/** Sample goal: the monthly set-aside from the split, seven months in a row, towards a motorbike. */
const GOAL = { total: 8_000_000, months: 7 };

/** Month the goal is reached at the same pace, counting from November 2026. */
function goalDate(saved: number, monthly: number) {
  const m = 10 + Math.ceil((GOAL.total - saved) / monthly);
  return `${MONTH_NAMES[m % 12]} de ${2026 + Math.floor(m / 12)}`;
}

/** Figures shown in more than one scene are formatted once so every scene reads the same text. */
export function sampleBindings(sample: Estimate): {
  hero: HeroBindings;
  split: SplitBindings;
  chat: ChatBindings;
} {
  const { filing } = sample;
  const split = paymentSplit(sample);
  const income = formatCop(sample.income);
  const contribution = formatCop(sample.total);
  const health = formatCop(sample.health.amount);
  const pension = formatCop(sample.pension?.amount ?? 0);
  const arl = formatCop(sample.risk.amount);
  const tax = formatCop(split.tax);
  const goal = formatCop(split.goal);
  const saved = split.goal * GOAL.months;
  return {
    hero: {
      strings: {
        contribution,
        breakdown: `Salud ${health} · Pensión ${pension} · ARL ${arl}`,
        progressText: formatPercent(filing.progress),
        remaining: `Te faltan ${formatCop(filing.remaining)}`,
        source: `UVT 2026 = ${formatCop(sample.uvt)}`,
      },
      numbers: { progress: filing.progress },
    },
    split: {
      strings: {
        total: income,
        yours: formatCop(split.yours),
        contribution,
        tax,
        goal,
      },
      numbers: { progress: 0 },
    },
    chat: {
      strings: {
        income,
        contribution,
        health,
        pension,
        arl,
        tax,
        earned: formatCop(sample.income - sample.total - split.tax),
        goalMonthly: goal,
        goalSaved: formatCop(saved),
        goalTotal: formatCop(GOAL.total),
        goalPercent: formatPercent(saved / GOAL.total),
        goalDate: goalDate(saved, split.goal),
      },
      numbers: { question: -1, goalProgress: saved / GOAL.total },
    },
  };
}
