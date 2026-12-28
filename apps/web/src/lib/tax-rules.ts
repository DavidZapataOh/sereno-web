/**
 * 2026 rules for freelancers (the landing's estimate, not the tax engine).
 * Every figure on the page comes from here; none is written by hand.
 * SMMLV 2026 verified (2026-11-16): Decreto 0159 of 2026-02-19 sets it, transitionally, at $1.750.905.
 */
export const UVT_2026 = 52_374;
export const SMMLV_2026 = 1_750_905; // Decreto 0159 de 2026 (transitional; revisit if it changes)
export const FILING_THRESHOLD_UVT = 1_400;
/** Gross income for the year, to the nearest thousand as article 868 of the Estatuto Tributario orders. */
export const FILING_THRESHOLD =
  Math.round((FILING_THRESHOLD_UVT * UVT_2026) / 1_000) * 1_000;

export const RATES = {
  contributionBase: 0.4, // IBC: 40% of a contractor's income
  health: 0.125,
  pension: 0.16,
  arlRiskClass1: 0.00522,
} as const;

/** Pension solidarity fund rate by IBC in minimum wages. */
function solidarityFundRate(ibcInSmmlv: number): number {
  if (ibcInSmmlv < 4) return 0;
  if (ibcInSmmlv < 16) return 0.01;
  if (ibcInSmmlv < 17) return 0.012;
  if (ibcInSmmlv < 18) return 0.014;
  if (ibcInSmmlv < 19) return 0.016;
  if (ibcInSmmlv <= 20) return 0.018;
  return 0.02;
}

/** Decreto 1990 de 2016: each contribution is rounded up to the next multiple of 100 pesos. */
const roundContribution = (n: number) =>
  Math.ceil(Math.round(n * 100) / 10_000) * 100;

export type ContributionBreakdown = {
  income: number;
  ibc: number;
  health: number;
  pension: number;
  arl: number;
  solidarity: number;
  total: number;
};

export function socialSecurityContribution(
  monthlyIncome: number,
): ContributionBreakdown {
  const income = Math.max(0, monthlyIncome);
  const ibc = Math.min(
    Math.max(income * RATES.contributionBase, SMMLV_2026),
    25 * SMMLV_2026,
  );
  const health = roundContribution(ibc * RATES.health);
  const pension = roundContribution(ibc * RATES.pension);
  const solidarity = roundContribution(
    ibc * solidarityFundRate(ibc / SMMLV_2026),
  );
  const arl = roundContribution(ibc * RATES.arlRiskClass1);
  return {
    income,
    ibc,
    health,
    pension,
    arl,
    solidarity,
    total: health + pension + solidarity + arl,
  };
}

export type FilingThresholdStatus = {
  annualIncome: number;
  threshold: number;
  progress: number;
  remaining: number;
  exceeded: boolean;
};

export function filingThreshold(
  monthlyIncome: number,
  months = 12,
): FilingThresholdStatus {
  const annualIncome = monthlyIncome * months;
  return {
    annualIncome,
    threshold: FILING_THRESHOLD,
    progress: Math.min(1, annualIncome / FILING_THRESHOLD),
    remaining: Math.max(0, FILING_THRESHOLD - annualIncome),
    exceeded: annualIncome >= FILING_THRESHOLD,
  };
}

const copFormat = new Intl.NumberFormat("es-CO", { maximumFractionDigits: 0 });
export const formatCop = (n: number) => `$${copFormat.format(Math.round(n))}`;
export const formatPercent = (r: number) => `${Math.round(r * 100)}%`;

/** The page's sample case: a contractor earning $4.800.000 a month. */
export const SAMPLE_INCOME = 4_800_000;
export const SAMPLE = {
  income: SAMPLE_INCOME,
  contribution: socialSecurityContribution(SAMPLE_INCOME),
  threshold: filingThreshold(SAMPLE_INCOME),
};
