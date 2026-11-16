import { businessDay } from "./holidays";

/**
 * Income tax deadlines for individuals (Decreto 2229 de 2023, art. 1.6.1.13.2.15), in force "for 2024 and
 * every following year": a fixed business day by the last two digits of the NIT, without the check digit.
 * August: 01-02 = 7th business day … 25-26 = 19th. September: 27-28 = 1st … 65-66 = 20th.
 * October: 67-68 = 1st … 99-00 = 17th.
 */
export type DeadlineSlot = { from: string; to: string; date: Date };

export function incomeTaxDeadlines(year: number): DeadlineSlot[] {
  const out: DeadlineSlot[] = [];
  for (let k = 0; k < 50; k++) {
    const a = 2 * k + 1,
      b = (2 * k + 2) % 100;
    const [month, n] =
      k < 13 ? [8, 7 + k] : k < 33 ? [9, k - 12] : [10, k - 32];
    out.push({
      from: String(a).padStart(2, "0"),
      to: String(b).padStart(2, "0"),
      date: businessDay(year, month, n),
    });
  }
  return out;
}

/** Deadline for the last two NIT digits ("00" to "99"). */
export function incomeTaxDeadline(
  year: number,
  nitLastTwoDigits: string,
): Date | null {
  if (!/^\d{2}$/.test(nitLastTwoDigits)) return null;
  const v = Number(nitLastTwoDigits) === 0 ? 100 : Number(nitLastTwoDigits);
  return incomeTaxDeadlines(year)[Math.ceil(v / 2) - 1]?.date ?? null;
}

const MONTHS = [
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
const WEEKDAYS = [
  "domingo",
  "lunes",
  "martes",
  "miércoles",
  "jueves",
  "viernes",
  "sábado",
];

export const formatLongDate = (d: Date) =>
  `${WEEKDAYS[d.getUTCDay()]} ${d.getUTCDate()} de ${MONTHS[d.getUTCMonth()]} de ${d.getUTCFullYear()}`;
export const formatShortDate = (d: Date) =>
  `${d.getUTCDate()} de ${MONTHS[d.getUTCMonth()]}`;
