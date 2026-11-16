/**
 * Festivos de Colombia (Ley 51 de 1983, "Ley Emiliani") para cualquier año.
 * Fijos, trasladables al lunes siguiente y los que dependen de la Pascua.
 */
const iso = (d: Date) => d.toISOString().slice(0, 10);
const utc = (y: number, m: number, d: number) =>
  new Date(Date.UTC(y, m - 1, d));
const sumar = (d: Date, dias: number) =>
  new Date(d.getTime() + dias * 86_400_000);

/** Domingo de Pascua (algoritmo gregoriano anónimo). */
function pascua(y: number): Date {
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
  const mes = Math.floor((h + l - 7 * m + 114) / 31),
    dia = ((h + l - 7 * m + 114) % 31) + 1;
  return utc(y, mes, dia);
}

/** Lleva la fecha al lunes siguiente si no cae en lunes. */
function aLunes(d: Date): Date {
  const dow = d.getUTCDay();
  return dow === 1 ? d : sumar(d, (8 - dow) % 7);
}

export function festivosColombia(y: number): Set<string> {
  const p = pascua(y);
  const fijos = [
    utc(y, 1, 1),
    utc(y, 5, 1),
    utc(y, 7, 20),
    utc(y, 8, 7),
    utc(y, 12, 8),
    utc(y, 12, 25),
  ];
  const trasladables = [
    utc(y, 1, 6),
    utc(y, 3, 19),
    utc(y, 6, 29),
    utc(y, 8, 15),
    utc(y, 10, 12),
    utc(y, 11, 1),
    utc(y, 11, 11),
  ].map(aLunes);
  const pascuales = [
    sumar(p, -3),
    sumar(p, -2),
    sumar(p, 43),
    sumar(p, 64),
    sumar(p, 71),
  ];
  return new Set([...fijos, ...trasladables, ...pascuales].map(iso));
}

/** El día hábil número n del mes (1-12); no hábiles: sábados, domingos y festivos (Decreto 2229 de 2023). */
export function diaHabil(y: number, mes: number, n: number): Date {
  const festivos = festivosColombia(y);
  let d = utc(y, mes, 1),
    cuenta = 0;
  for (;;) {
    const dow = d.getUTCDay();
    if (dow !== 0 && dow !== 6 && !festivos.has(iso(d))) {
      cuenta++;
      if (cuenta === n) return d;
    }
    d = sumar(d, 1);
  }
}
