import { diaHabil } from "./festivos";

/**
 * Plazos de la declaración de renta de personas naturales (Decreto 2229 de 2023, art. 1.6.1.13.2.15),
 * vigentes "para 2024 y en adelante para cada año subsiguiente": día hábil fijo según los dos últimos
 * dígitos del NIT, sin el dígito de verificación.
 * Agosto: 01-02 = 7.º día hábil … 25-26 = 19.º. Septiembre: 27-28 = 1.º … 65-66 = 20.º.
 * Octubre: 67-68 = 1.º … 99-00 = 17.º.
 */
export type Plazo = { desde: string; hasta: string; fecha: Date };

export function plazosRenta(anio: number): Plazo[] {
  const out: Plazo[] = [];
  for (let k = 0; k < 50; k++) {
    const a = 2 * k + 1,
      b = (2 * k + 2) % 100;
    const [mes, n] = k < 13 ? [8, 7 + k] : k < 33 ? [9, k - 12] : [10, k - 32];
    out.push({
      desde: String(a).padStart(2, "0"),
      hasta: String(b).padStart(2, "0"),
      fecha: diaHabil(anio, mes, n),
    });
  }
  return out;
}

/** Fecha límite para unos dos últimos dígitos del NIT ("00" a "99"). */
export function fechaRenta(anio: number, dos: string): Date | null {
  if (!/^\d{2}$/.test(dos)) return null;
  const v = Number(dos) === 0 ? 100 : Number(dos);
  return plazosRenta(anio)[Math.ceil(v / 2) - 1]?.fecha ?? null;
}

const MESES = [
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
const DIAS = [
  "domingo",
  "lunes",
  "martes",
  "miércoles",
  "jueves",
  "viernes",
  "sábado",
];

export const fechaLarga = (d: Date) =>
  `${DIAS[d.getUTCDay()]} ${d.getUTCDate()} de ${MESES[d.getUTCMonth()]} de ${d.getUTCFullYear()}`;
export const fechaCorta = (d: Date) =>
  `${d.getUTCDate()} de ${MESES[d.getUTCMonth()]}`;
