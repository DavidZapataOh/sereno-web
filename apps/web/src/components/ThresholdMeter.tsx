"use client";

import { useEffect, useMemo, useRef, useState } from "react";
import { track, incomeBand } from "@/lib/analytics";
import {
  SAMPLE_INCOME,
  UVT_2026,
  SMMLV_2026,
  formatCop,
  formatPercent,
  socialSecurityContribution,
  filingThreshold,
} from "@/lib/tax-rules";
import s from "./Sections.module.css";

const digitsOnly = (v: string) =>
  Number(v.replace(/\D/g, "").slice(0, 10)) || 0;
const fmt = new Intl.NumberFormat("es-CO");

type Props = { full?: boolean; initialIncome?: number };

/** Contribution and DIAN threshold meter: a teaser on the home page, the full breakdown on /medidor. */
export function ThresholdMeter({
  full = false,
  initialIncome = SAMPLE_INCOME,
}: Props) {
  const [income, setIncome] = useState(initialIncome);
  const touched = useRef(false);

  // Result seen: 1.2 s after the last change, with an income entered.
  useEffect(() => {
    if (!touched.current || !income) return;
    const id = setTimeout(
      () =>
        track("medidor_completed", {
          income_band: incomeBand(income),
          full,
        }),
      1200,
    );
    return () => clearTimeout(id);
  }, [income, full]);
  const p = useMemo(() => socialSecurityContribution(income), [income]);
  const t = useMemo(() => filingThreshold(income), [income]);
  const empty = income <= 0;
  const belowMinimum = !empty && income * 0.4 < SMMLV_2026;

  return (
    <div className={`${s.meter} ${full ? s.meterFull : ""}`}>
      <label className={s.inputLabel} htmlFor="ingreso">
        ¿Cuánto te pagan al mes?
      </label>
      <div className={s.inputWrap}>
        <span aria-hidden="true">$</span>
        <input
          id="ingreso"
          inputMode="numeric"
          autoComplete="off"
          className={`${s.input} num`}
          value={income ? fmt.format(income) : ""}
          placeholder="4.800.000"
          onChange={(e) => {
            if (!touched.current) {
              touched.current = true;
              track("medidor_started", { full });
            }
            setIncome(digitsOnly(e.target.value));
          }}
          aria-describedby="ingreso-ayuda"
        />
      </div>
      <p id="ingreso-ayuda" className={s.help}>
        Lo que facturas en tu cuenta de cobro, antes de descuentos.
      </p>

      <div className={s.result} aria-live="polite" data-ph-mask>
        {empty ? (
          <p className={s.empty}>
            Escribe cuánto te pagan y aquí aparece tu planilla.
          </p>
        ) : (
          <>
            <div className={s.resultRow}>
              <span>Tu planilla del mes</span>
              <strong className="num">{formatCop(p.total)}</strong>
            </div>
            {full && (
              <dl className={`${s.breakdownList} num`}>
                <div>
                  <dt>Base (IBC){belowMinimum ? ", mínimo legal" : ", 40%"}</dt>
                  <dd>{formatCop(p.ibc)}</dd>
                </div>
                <div>
                  <dt>Salud 12,5%</dt>
                  <dd>{formatCop(p.health)}</dd>
                </div>
                <div>
                  <dt>Pensión 16%</dt>
                  <dd>{formatCop(p.pension)}</dd>
                </div>
                {p.solidarity > 0 && (
                  <div>
                    <dt>Fondo de solidaridad</dt>
                    <dd>{formatCop(p.solidarity)}</dd>
                  </div>
                )}
                <div>
                  <dt>ARL riesgo I, 0,522%</dt>
                  <dd>{formatCop(p.arl)}</dd>
                </div>
              </dl>
            )}
            <div className={s.thresholdBlock}>
              <div className={s.resultRow}>
                <span>Tope DIAN 2026</span>
                <strong className="num">{formatPercent(t.progress)}</strong>
              </div>
              <div className={s.meterLight} aria-hidden="true">
                <span style={{ inlineSize: formatPercent(t.progress) }} />
              </div>
              <p className={`${s.thresholdText} num`}>
                {t.exceeded
                  ? `Con ${formatCop(t.annualIncome)} en el año pasas el tope de ${formatCop(t.threshold)}: te toca declarar. Declarar no siempre es pagar.`
                  : `Si sigues así, en el año sumas ${formatCop(t.annualIncome)}. Te faltan ${formatCop(t.remaining)} para tener que declarar.`}
              </p>
            </div>
          </>
        )}
      </div>

      <p className={`${s.source} num`}>
        Estimación con la norma 2026: UVT {formatCop(UVT_2026)}, tope de 1.400
        UVT, base del 40% y ARL riesgo I.
      </p>
      {!full && (
        <a
          className={s.ctaAmber}
          href={`/medidor?ingreso=${income || SAMPLE_INCOME}`}
        >
          Ver mi planilla completa
        </a>
      )}
    </div>
  );
}
