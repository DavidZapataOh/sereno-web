import { SAMPLE, formatCop } from "@/lib/tax-rules";
import s from "./Sections.module.css";

/** Reparto de un pago. Planilla calculada con la norma; DIAN y meta son decisiones de ejemplo del usuario. */
const APARTADO_DIAN = 300_000;
const META = 300_000;
const planilla = SAMPLE.contribution.total;
const tuya = SAMPLE.income - planilla - APARTADO_DIAN - META;

/** Reparto de ejemplo, compartido con la versión Rive. */
export const REPARTO = { tuya, planilla, dian: APARTADO_DIAN, meta: META };

const PARTES = [
  {
    id: "tuya",
    label: "Tuya, para vivir",
    valor: tuya,
    nota: "Lo que de verdad puedes gastar",
  },
  {
    id: "planilla",
    label: "Planilla",
    valor: planilla,
    nota: "Salud, pensión y ARL de este mes",
  },
  {
    id: "dian",
    label: "Para la DIAN",
    valor: APARTADO_DIAN,
    nota: "Lo que decides apartar para la renta",
  },
  {
    id: "meta",
    label: "Meta: moto",
    valor: META,
    nota: "Plata con nombre, que no se esfuma",
  },
] as const;

export function Split() {
  return (
    <figure className={s.split} aria-label="Ejemplo de cómo se reparte un pago">
      <div className={s.splitHead}>
        <p className={s.splitLabel}>Te pagaron</p>
        <span className={s.chipLight}>Ejemplo</span>
      </div>
      <p className={`${s.splitTotal} num`}>{formatCop(SAMPLE.income)}</p>

      <div
        className={s.splitBar}
        role="img"
        aria-label={PARTES.map((p) => `${p.label} ${formatCop(p.valor)}`).join(
          ", ",
        )}
      >
        {PARTES.map((p) => (
          <span
            key={p.id}
            className={`${s.seg} ${s[`seg_${p.id}`]}`}
            style={{ flexGrow: p.valor }}
          />
        ))}
      </div>

      <ul className={s.splitLegend}>
        {PARTES.map((p) => (
          <li key={p.id} className={s[`leg_${p.id}`]}>
            <span className={s.dot} aria-hidden="true" />
            <span className={s.legLabel}>{p.label}</span>
            <span className={`${s.legValue} num`}>{formatCop(p.valor)}</span>
            <span className={s.legNote}>{p.nota}</span>
          </li>
        ))}
      </ul>
      <figcaption className={s.splitCaption}>
        La planilla sale de la norma 2026. Lo de la DIAN y la meta lo decides
        tú; Sereno nunca mueve tu plata.
      </figcaption>
    </figure>
  );
}
