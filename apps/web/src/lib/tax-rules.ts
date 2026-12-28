import { createHash } from "node:crypto";
import { formatCop, formatNumber, formatRate } from "./format";

type Bracket = { minimum_wages: number; inclusive: boolean; rate: number };
type Value =
  | "rule"
  | "unsettled"
  | Record<"pesos", number>
  | { uvt: number }
  | { minimum_wages: number }
  | { rate: number }
  | { brackets: Bracket[] }
  | { by_activity: Record<string, number> };

/** What the law sets between two days, both included, and where it says so. */
export type Parameter = {
  value: Value;
  from: string;
  to: string;
  source: { norm: string; article: string; url: string; consulted: string };
};

type Package = {
  id: string;
  revision: number;
  tax_year: number;
  parameters: Record<string, Parameter[]>;
};

export type PublishedPackage = Package & {
  file: string;
  /** Exactly what is hashed: not one byte more. */
  text: string;
  hash: string;
};

export function publish(texts: string[]): PublishedPackage[] {
  return texts.map((text) => {
    const parsed = JSON.parse(text) as Package;
    return {
      ...parsed,
      text,
      file: `${parsed.id}-${parsed.revision}.json`,
      hash: createHash("sha256").update(text).digest("hex"),
    };
  });
}

/** The one in use for each year: its last revision. */
export function newest(packages: PublishedPackage[]): PublishedPackage[] {
  const byYear = new Map<number, PublishedPackage>();
  for (const one of packages) {
    const known = byYear.get(one.tax_year);
    if (!known || known.revision < one.revision) byYear.set(one.tax_year, one);
  }
  return [...byYear.values()].sort((a, b) => a.tax_year - b.tax_year);
}

const wages = (n: number) =>
  `${formatNumber(n)} ${n === 1 ? "salario mínimo" : "salarios mínimos"}`;

/** In minimum wages of the base, as the topic says. */
function bracket({ minimum_wages: start, inclusive }: Bracket, next?: Bracket) {
  const from = `${inclusive ? "desde" : "más de"} ${start}`;
  if (!next) return from;
  const to = `${next.inclusive ? "menos de" : "hasta"} ${next.minimum_wages}`;
  return start === 0 ? to : `${from}, ${to}`;
}

/** The lines that say a value, and what each is for when it depends on the base. */
export function describe(value: Value): { figure: string; when?: string }[] {
  if (value === "rule") return [{ figure: "Vigente" }];
  if (value === "unsettled") return [{ figure: "Sin definir" }];
  if ("pesos" in value) return [{ figure: formatCop(value["pesos"]) }];
  if ("uvt" in value) return [{ figure: `${formatNumber(value.uvt)} UVT` }];
  if ("minimum_wages" in value) return [{ figure: wages(value.minimum_wages) }];
  if ("rate" in value) return [{ figure: formatRate(value.rate) }];
  if ("brackets" in value)
    return value.brackets.map((one, i) => ({
      figure: formatRate(one.rate),
      when: bracket(one, value.brackets[i + 1]),
    }));
  throw new Error("the rates of each activity go in a table of their own");
}

const MONTHS =
  "enero febrero marzo abril mayo junio julio agosto septiembre octubre noviembre diciembre".split(
    " ",
  );

export const monthOf = (day: string) => MONTHS[Number(day.slice(5, 7)) - 1];

/** "De enero a marzo", or nothing when it is the whole year. */
export function period({ from, to }: Pick<Parameter, "from" | "to">) {
  if (from.endsWith("-01-01") && to.endsWith("-12-31")) return null;
  return `De ${monthOf(from)} a ${monthOf(to)}`;
}

type Rule = { name: string; note?: string };
type Topic = {
  id: string;
  title: string;
  lede: string;
  rules: Record<string, Rule>;
};

/** Every parameter of the packages but the presumed costs, in plain words. */
export const TOPICS: Topic[] = [
  {
    id: "valores",
    title: "Los valores del año",
    lede: "Casi todo lo demás se mide con estos dos.",
    rules: {
      minimum_wage: { name: "Salario mínimo mensual" },
      uvt: {
        name: "UVT",
        note: "La unidad con la que la DIAN mide topes y sanciones.",
      },
    },
  },
  {
    id: "declarar",
    title: "Cuándo te toca declarar renta",
    lede: "Basta con pasar uno de los topes en el año, o con ser responsable del IVA. La columna de 2026 es para lo que ganaste en 2026, que se declara en 2027. Para lo que ganes en 2027 entendemos que ya aplica la Ley 2646 de 2026, que baja el tope de ingresos y agrega otro, de renta líquida gravable. Publicaremos esas reglas cuando la DIAN fije la UVT de 2027.",
    rules: {
      filing_income: {
        name: "Ingresos brutos",
        note: "Desde este monto. No cuentan la venta de activos fijos, como un carro o una casa, ni las loterías, rifas y apuestas.",
      },
      filing_equity: {
        name: "Patrimonio bruto",
        note: "Más de este monto en lo que tienes al 31 de diciembre, sin restar deudas.",
      },
      filing_card_spending: {
        name: "Consumos con tarjeta de crédito",
        note: "Más de este monto.",
      },
      filing_purchases: {
        name: "Compras y consumos en total",
        note: "Más de este monto.",
      },
      filing_deposits: {
        name: "Consignaciones, depósitos e inversiones",
        note: "Más de este monto.",
      },
      filing_vat_responsible: {
        name: "Ser responsable del IVA",
        note: "Obliga a declarar aunque no llegues a ningún tope.",
      },
      filing_simple_regime: {
        name: "Estar en el régimen simple",
        note: "No presentas esta declaración, sino la anual de ese régimen.",
      },
    },
  },
  {
    id: "base",
    title: "Sobre qué se calcula tu planilla",
    lede: "Para quien trabaja por su cuenta. Desde abril de 2027, muchos contratantes tendrán que descontar los aportes de lo que te pagan y girarlos por ti (Ley 2646 de 2026, art. 161).",
    rules: {
      contribution_duty: {
        name: "Desde cuánto te toca cotizar",
        note: "Lo que ganas al mes, ya restados los costos que la ley permite.",
      },
      contribution_base: {
        name: "Base de cotización (IBC)",
        note: "La parte de tus ingresos sobre la que se cotiza.",
      },
      contribution_base_minimum: { name: "Base mínima" },
      contribution_base_maximum: { name: "Base máxima" },
      contribution_part_of_month: {
        name: "Trabajar solo una parte del mes",
        note: "Con contratos de más de un mes, el mes en que empiezas o terminas se cotiza por los días.",
      },
      proven_costs: {
        name: "Restar los costos que puedes probar",
        note: "Para actividades por cuenta propia. En los contratos de servicios personales no se restan.",
      },
      contribution_rounding: {
        name: "Redondeo",
        note: "Cada aporte sube al siguiente múltiplo de $100.",
      },
    },
  },
  {
    id: "aportes",
    title: "Cuánto se aporta a salud y pensión",
    lede: "Cada porcentaje va sobre toda la base, no solo sobre lo que pasa del rango. Los rangos están en salarios mínimos.",
    rules: {
      health: { name: "Salud" },
      pension: { name: "Pensión" },
      solidarity_fund: { name: "Fondo de Solidaridad, cuenta de solidaridad" },
      subsistence_fund: {
        name: "Fondo de Solidaridad, cuenta de subsistencia",
      },
    },
  },
  {
    id: "transicion",
    title: "Si la reforma pensional no te cambia",
    lede: "Sigues con las reglas de antes si al 1 de abril de 2027 tienes al menos 750 semanas cotizadas (mujer) o 900 (hombre).",
    rules: {
      pension_transition: {
        name: "Pensión",
      },
      solidarity_fund_transition: {
        name: "Fondo de Solidaridad, cuenta de solidaridad",
      },
      subsistence_fund_transition: {
        name: "Fondo de Solidaridad, cuenta de subsistencia",
      },
    },
  },
  {
    id: "sin-pension",
    title: "Quién no cotiza a pensión",
    lede: "Sí sigue cotizando a salud. Estos son los casos que hoy calcula Sereno; hay otros, como quien ya recibió la indemnización o la devolución de sus aportes, o quien está en un régimen especial.",
    rules: {
      pension_exempt_pensioner: {
        name: "Quien ya tiene pensión",
        note: "De vejez, jubilación o invalidez. La de sobreviviente no cuenta.",
      },
      pension_exempt_qualified: {
        name: "Quien ya cumplió los requisitos para pensionarse",
        note: "O para que le paguen la indemnización o le devuelvan sus aportes.",
      },
      pension_exempt_age: {
        name: "Quien nunca cotizó y ya cumplió la edad",
        note: "50 años si es mujer y 55 si es hombre.",
      },
    },
  },
  {
    id: "riesgos",
    title: "Riesgos laborales (ARL)",
    lede: "Depende de lo peligroso que sea el trabajo.",
    rules: {
      occupational_risk_1: { name: "Riesgo I" },
      occupational_risk_2: { name: "Riesgo II" },
      occupational_risk_3: { name: "Riesgo III" },
      occupational_risk_4: { name: "Riesgo IV" },
      occupational_risk_5: { name: "Riesgo V" },
      occupational_risk_payer: {
        name: "Quién la paga",
        note: "En riesgo I, II y III, el contratista. En IV y V, quien lo contrata. Si trabajas por cuenta propia y sin contrato, afiliarte es voluntario, salvo en actividades de alto riesgo.",
      },
    },
  },
];

/** The sections of the CIIU, revision 4 for Colombia. */
export const ACTIVITIES: Record<string, string> = {
  A: "Agricultura, ganadería, caza, silvicultura y pesca",
  B: "Explotación de minas y canteras",
  C: "Industrias manufactureras",
  D: "Electricidad, gas, vapor y aire acondicionado",
  E: "Agua, aguas residuales y desechos",
  F: "Construcción",
  G: "Comercio y reparación de vehículos",
  H: "Transporte y almacenamiento",
  I: "Alojamiento y servicios de comida",
  J: "Información y comunicaciones",
  K: "Actividades financieras y de seguros",
  L: "Actividades inmobiliarias",
  M: "Actividades profesionales, científicas y técnicas",
  N: "Servicios administrativos y de apoyo",
  O: "Administración pública y defensa",
  P: "Educación",
  Q: "Salud y asistencia social",
  R: "Actividades artísticas, de entretenimiento y recreación",
  S: "Otras actividades de servicios",
  T: "Actividades de los hogares",
  U: "Organizaciones extraterritoriales",
  rest: "Las demás actividades",
  capital: "Rentas de capital, como arriendos e intereses",
};
