/**
 * Colombian public holidays (Ley 51 de 1983, "Ley Emiliani") for any year:
 * fixed dates, dates moved to the following Monday, and Easter-relative ones.
 */
const iso = (d: Date) => d.toISOString().slice(0, 10);
const utc = (y: number, m: number, d: number) =>
  new Date(Date.UTC(y, m - 1, d));
const addDays = (d: Date, days: number) =>
  new Date(d.getTime() + days * 86_400_000);

/** Easter Sunday (anonymous Gregorian algorithm). */
function easter(y: number): Date {
  const a = y % 19,
    b = Math.floor(y / 100),
    c = y % 100;
  const d = Math.floor(b / 4),
    e = b % 4,
    f = Math.floor((b + 8) / 25);
  const g = Math.floor((b - f + 1) / 3),
    h = (19 * a + b - d - g + 15) % 30;
  const i = Math.floor(c / 4),
    k = c % 4,
    l = (32 + 2 * e + 2 * i - h - k) % 7;
  const m = Math.floor((a + 11 * h + 22 * l) / 451);
  const month = Math.floor((h + l - 7 * m + 114) / 31),
    day = ((h + l - 7 * m + 114) % 31) + 1;
  return utc(y, month, day);
}

function toMonday(d: Date): Date {
  const dow = d.getUTCDay();
  return dow === 1 ? d : addDays(d, (8 - dow) % 7);
}

export function colombianHolidays(y: number): Set<string> {
  const e = easter(y);
  const fixed = [
    utc(y, 1, 1),
    utc(y, 5, 1),
    utc(y, 7, 20),
    utc(y, 8, 7),
    utc(y, 12, 8),
    utc(y, 12, 25),
  ];
  const movable = [
    utc(y, 1, 6),
    utc(y, 3, 19),
    utc(y, 6, 29),
    utc(y, 8, 15),
    utc(y, 10, 12),
    utc(y, 11, 1),
    utc(y, 11, 11),
  ].map(toMonday);
  const easterRelative = [
    addDays(e, -3),
    addDays(e, -2),
    addDays(e, 43),
    addDays(e, 64),
    addDays(e, 71),
  ];
  return new Set([...fixed, ...movable, ...easterRelative].map(iso));
}

/** The n-th business day of the month (1-12); non-business: Saturdays, Sundays and holidays (Decreto 2229 de 2023). */
export function businessDay(y: number, month: number, n: number): Date {
  const holidays = colombianHolidays(y);
  let d = utc(y, month, 1),
    count = 0;
  for (;;) {
    const dow = d.getUTCDay();
    if (dow !== 0 && dow !== 6 && !holidays.has(iso(d))) {
      count++;
      if (count === n) return d;
    }
    d = addDays(d, 1);
  }
}
