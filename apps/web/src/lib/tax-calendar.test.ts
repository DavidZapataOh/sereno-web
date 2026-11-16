import { expect, test } from "vitest";
import {
  formatLongDate,
  incomeTaxDeadline,
  incomeTaxDeadlines,
} from "./tax-calendar";

// Day of month for each NIT pair, from the DIAN 2026 tax calendar (Calendario_Tributario_2026.pdf).
const DIAN_2026 = [
  12, 13, 14, 18, 19, 20, 21, 24, 25, 26, 27, 28, 31, 1, 2, 3, 4, 7, 8, 9, 10,
  11, 14, 15, 16, 17, 18, 21, 22, 23, 24, 25, 28, 1, 2, 5, 6, 7, 8, 9, 13, 14,
  15, 16, 19, 20, 21, 22, 23, 26,
];

test("incomeTaxDeadlines 2026 matches the 50 DIAN dates", () => {
  expect(incomeTaxDeadlines(2026).map((s) => s.date.getUTCDate())).toEqual(
    DIAN_2026,
  );
});

test("incomeTaxDeadline edge inputs", () => {
  expect(formatLongDate(incomeTaxDeadline(2027, "01")!)).toBe(
    "martes 10 de agosto de 2027",
  );
  expect(formatLongDate(incomeTaxDeadline(2027, "03")!)).toBe(
    "miércoles 11 de agosto de 2027",
  );
  expect(formatLongDate(incomeTaxDeadline(2027, "47")!)).toBe(
    "miércoles 15 de septiembre de 2027",
  );
  expect(incomeTaxDeadline(2027, "00")).toEqual(incomeTaxDeadline(2027, "99"));
  expect(formatLongDate(incomeTaxDeadline(2027, "00")!)).toBe(
    "martes 26 de octubre de 2027",
  );
  for (const bad of ["0", "5", "5a", "ab", "123", ""])
    expect(incomeTaxDeadline(2027, bad)).toBeNull();
});
