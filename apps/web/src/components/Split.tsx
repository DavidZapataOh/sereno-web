import { SAMPLE, formatCop } from "@/lib/tax-rules";
import s from "./Sections.module.css";

// The contribution comes from the tax rules; the tax set-aside and the goal are sample user choices.
const TAX_SET_ASIDE = 300_000;
const GOAL = 300_000;
const contribution = SAMPLE.contribution.total;
const yours = SAMPLE.income - contribution - TAX_SET_ASIDE - GOAL;

/** Sample payment split, shared with the Rive version. */
export const PAYMENT_SPLIT = {
  yours,
  contribution,
  tax: TAX_SET_ASIDE,
  goal: GOAL,
};

const PARTS = [
  {
    id: "yours",
    label: "Tuya, para vivir",
    value: yours,
    note: "Lo que de verdad puedes gastar",
  },
  {
    id: "contribution",
    label: "Planilla",
    value: contribution,
    note: "Salud, pensión y ARL de este mes",
  },
  {
    id: "tax",
    label: "Para la DIAN",
    value: TAX_SET_ASIDE,
    note: "Lo que decides apartar para la renta",
  },
  {
    id: "goal",
    label: "Meta: moto",
    value: GOAL,
    note: "Plata con nombre, que no se esfuma",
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
        aria-label={PARTS.map((p) => `${p.label} ${formatCop(p.value)}`).join(
          ", ",
        )}
      >
        {PARTS.map((p) => (
          <span
            key={p.id}
            className={`${s.seg} ${s[`seg_${p.id}`]}`}
            style={{ flexGrow: p.value }}
          />
        ))}
      </div>

      <ul className={s.splitLegend}>
        {PARTS.map((p) => (
          <li key={p.id} className={s[`leg_${p.id}`]}>
            <span className={s.dot} aria-hidden="true" />
            <span className={s.legLabel}>{p.label}</span>
            <span className={`${s.legValue} num`}>{formatCop(p.value)}</span>
            <span className={s.legNote}>{p.note}</span>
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
