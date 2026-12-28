const number = new Intl.NumberFormat("es-CO", { maximumFractionDigits: 3 });
const whole = new Intl.NumberFormat("es-CO", { maximumFractionDigits: 0 });

export const formatNumber = (n: number) => number.format(n);
export const formatCop = (n: number) => `$${whole.format(n)}`;
export const formatPercent = (r: number) => `${Math.round(r * 100)}%`;
/** A rate of the tax engine, in millionths. */
export const formatRate = (r: number) => `${number.format(r / 10_000)}%`;
