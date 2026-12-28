import type { PaymentSplit } from "@/lib/payment-split";
import { formatCop } from "@/lib/format";
import s from "./Sections.module.css";

const PARTS = [
  {
    id: "yours",
    label: "Tuya, para vivir",
    note: "Lo que de verdad puedes gastar",
  },
  {
    id: "contribution",
    label: "Planilla",
    note: "Salud, pensión y ARL de este mes",
  },
  {
    id: "tax",
    label: "Para la DIAN",
    note: "Lo que decides apartar para la renta",
  },
  {
    id: "goal",
    label: "Meta: moto",
    note: "Plata con nombre, que no se esfuma",
  },
] as const;

export function Split({ split }: { split: PaymentSplit }) {
  return (
    <figure className={s.split} aria-label="Ejemplo de cómo se reparte un pago">
      <div className={s.splitHead}>
        <p className={s.splitLabel}>Te pagaron</p>
        <span className={s.chipLight}>Ejemplo</span>
      </div>
      <p className={`${s.splitTotal} num`}>{formatCop(split.income)}</p>

      <div
        className={s.splitBar}
        role="img"
        aria-label={PARTS.map(
          (p) => `${p.label} ${formatCop(split[p.id])}`,
        ).join(", ")}
      >
        {PARTS.map((p) => (
          <span
            key={p.id}
            className={`${s.seg} ${s[`seg_${p.id}`]}`}
            style={{ flexGrow: split[p.id] }}
          />
        ))}
      </div>

      <ul className={s.splitLegend}>
        {PARTS.map((p) => (
          <li key={p.id} className={s[`leg_${p.id}`]}>
            <span className={s.dot} aria-hidden="true" />
            <span className={s.legLabel}>{p.label}</span>
            <span className={`${s.legValue} num`}>
              {formatCop(split[p.id])}
            </span>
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
