/**
 * Norma 2026 para independientes (estimación de la landing, no el motor fiscal).
 * Toda cifra de la página sale de aquí; nada se escribe a mano.
 * SMMLV 2026 verificado (16-11-2026): Decreto 0159 del 19-02-2026 lo fija, de forma transitoria, en $1.750.905.
 */
export const UVT_2026 = 52_374;
export const SMMLV_2026 = 1_750_905; // Decreto 0159 de 2026 (fijación transitoria; revisar si cambia)
export const TOPE_INGRESOS_UVT = 1_400;
export const TOPE_INGRESOS = TOPE_INGRESOS_UVT * UVT_2026; // ingresos brutos del año

export const TARIFAS = {
  ibc: 0.4, // base de cotización: 40% de los ingresos del contratista
  salud: 0.125,
  pension: 0.16,
  arlRiesgo1: 0.00522,
} as const;

/** Fondo de solidaridad pensional según el IBC en salarios mínimos. */
function fsp(ibcEnSmmlv: number): number {
  if (ibcEnSmmlv < 4) return 0;
  if (ibcEnSmmlv < 16) return 0.01;
  if (ibcEnSmmlv < 17) return 0.012;
  if (ibcEnSmmlv < 18) return 0.014;
  if (ibcEnSmmlv < 19) return 0.016;
  if (ibcEnSmmlv <= 20) return 0.018;
  return 0.02;
}

/** Decreto 1990 de 2016: cada aporte se aproxima al múltiplo de 100 superior. */
const aporte = (n: number) => Math.ceil(Math.round(n * 100) / 10_000) * 100;

export type Planilla = {
  ingreso: number;
  ibc: number;
  salud: number;
  pension: number;
  arl: number;
  solidaridad: number;
  total: number;
};

export function planilla(ingresoMensual: number): Planilla {
  const ingreso = Math.max(0, ingresoMensual);
  const ibc = Math.min(
    Math.max(ingreso * TARIFAS.ibc, SMMLV_2026),
    25 * SMMLV_2026,
  );
  const salud = aporte(ibc * TARIFAS.salud);
  const pension = aporte(ibc * TARIFAS.pension);
  const solidaridad = aporte(ibc * fsp(ibc / SMMLV_2026));
  const arl = aporte(ibc * TARIFAS.arlRiesgo1);
  return {
    ingreso,
    ibc,
    salud,
    pension,
    arl,
    solidaridad,
    total: salud + pension + solidaridad + arl,
  };
}

export type Tope = {
  anual: number;
  tope: number;
  avance: number;
  faltan: number;
  pasaste: boolean;
};

export function topeDian(ingresoMensual: number, meses = 12): Tope {
  const anual = ingresoMensual * meses;
  return {
    anual,
    tope: TOPE_INGRESOS,
    avance: Math.min(1, anual / TOPE_INGRESOS),
    faltan: Math.max(0, TOPE_INGRESOS - anual),
    pasaste: anual >= TOPE_INGRESOS,
  };
}

const fmt = new Intl.NumberFormat("es-CO", { maximumFractionDigits: 0 });
export const pesos = (n: number) => `$${fmt.format(Math.round(n))}`;
export const porcentaje = (r: number) => `${Math.round(r * 100)}%`;

/** El caso de ejemplo de toda la página: contratista OPS con $4.800.000 al mes. */
export const EJEMPLO_INGRESO = 4_800_000;
export const EJEMPLO = {
  ingreso: EJEMPLO_INGRESO,
  planilla: planilla(EJEMPLO_INGRESO),
  tope: topeDian(EJEMPLO_INGRESO),
};
