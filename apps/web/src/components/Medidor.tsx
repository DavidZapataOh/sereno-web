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

const soloDigitos = (v: string) =>
  Number(v.replace(/\D/g, "").slice(0, 10)) || 0;
const fmt = new Intl.NumberFormat("es-CO");

type Props = { completo?: boolean; inicial?: number };

/** Medidor de planilla y tope DIAN. En la landing es el teaser; en /medidor muestra el desglose completo. */
export function Medidor({ completo = false, inicial = SAMPLE_INCOME }: Props) {
  const [ingreso, setIngreso] = useState(inicial);
  const tocado = useRef(false);

  // Resultado visto: 1,2 s después del último cambio, con el ingreso en rango.
  useEffect(() => {
    if (!tocado.current || !ingreso) return;
    const id = setTimeout(
      () =>
        track("medidor_completed", {
          income_band: incomeBand(ingreso),
          full: completo,
        }),
      1200,
    );
    return () => clearTimeout(id);
  }, [ingreso, completo]);
  const p = useMemo(() => socialSecurityContribution(ingreso), [ingreso]);
  const t = useMemo(() => filingThreshold(ingreso), [ingreso]);
  const vacio = ingreso <= 0;
  const bajoMinimo = !vacio && ingreso * 0.4 < SMMLV_2026;

  return (
    <div className={`${s.medidor} ${completo ? s.medidorCompleto : ""}`}>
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
          value={ingreso ? fmt.format(ingreso) : ""}
          placeholder="4.800.000"
          onChange={(e) => {
            if (!tocado.current) {
              tocado.current = true;
              track("medidor_started", { full: completo });
            }
            setIngreso(soloDigitos(e.target.value));
          }}
          aria-describedby="ingreso-ayuda"
        />
      </div>
      <p id="ingreso-ayuda" className={s.help}>
        Lo que facturas en tu cuenta de cobro, antes de descuentos.
      </p>

      <div className={s.result} aria-live="polite" data-ph-mask>
        {vacio ? (
          <p className={s.empty}>
            Escribe cuánto te pagan y aquí aparece tu planilla.
          </p>
        ) : (
          <>
            <div className={s.resultRow}>
              <span>Tu planilla del mes</span>
              <strong className="num">{formatCop(p.total)}</strong>
            </div>
            {completo && (
              <dl className={`${s.breakdownList} num`}>
                <div>
                  <dt>Base (IBC){bajoMinimo ? ", mínimo legal" : ", 40%"}</dt>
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
            <div className={s.topeBlock}>
              <div className={s.resultRow}>
                <span>Tope DIAN 2026</span>
                <strong className="num">{formatPercent(t.progress)}</strong>
              </div>
              <div className={s.meterLight} aria-hidden="true">
                <span style={{ inlineSize: formatPercent(t.progress) }} />
              </div>
              <p className={`${s.topeText} num`}>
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
      {!completo && (
        <a
          className={s.ctaAmber}
          href={`/medidor?ingreso=${ingreso || SAMPLE_INCOME}`}
        >
          Ver mi planilla completa
        </a>
      )}
    </div>
  );
}
