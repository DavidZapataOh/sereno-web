"use client";

import { useEffect, useMemo, useRef, useState } from "react";
import { track, incomeBand } from "@/lib/analytics";
import {
  estimate,
  type Engine,
  type Estimate,
  type PensionExemption,
} from "@/lib/estimate";
import {
  formatCop,
  formatNumber,
  formatPercent,
  formatRate,
} from "@/lib/format";
import { loadEngine } from "@/lib/load-engine";
import s from "./Sections.module.css";

const digitsOnly = (v: string) =>
  Number(v.replace(/\D/g, "").slice(0, 10)) || 0;

const PENSION: { value: PensionExemption | null; label: string }[] = [
  { value: null, label: "Sí" },
  { value: "pensioner", label: "No, ya tengo mi pensión" },
  {
    value: "age",
    label:
      "No, nunca he cotizado y ya cumplí 50 años (mujer) o 55 años (hombre)",
  },
];

function baseNote({ base }: Estimate) {
  if (base.amount === base.minimum) return "mínimo legal";
  if (base.amount === base.maximum) return "máximo legal";
  return formatRate(base.rate);
}

type Props = {
  full?: boolean;
  /** Worked out on the server: the engine is only downloaded by who changes something. */
  initial: Estimate;
};

/** Contribution and DIAN threshold meter: a teaser on the home page, the full breakdown on /medidor. */
export function ThresholdMeter({ full = false, initial }: Props) {
  const [income, setIncome] = useState(initial.income);
  const [exemption, setExemption] = useState<PensionExemption | null>(null);
  const [engine, setEngine] = useState<Engine | null>(null);
  const [failed, setFailed] = useState(false);
  const touched = useRef(false);

  function load() {
    if (engine) return;
    setFailed(false);
    loadEngine().then(
      (loaded) => setEngine(() => loaded),
      () => setFailed(true),
    );
  }

  function touch() {
    load();
    if (touched.current) return;
    touched.current = true;
    track("medidor_started", { full });
  }

  const p = useMemo(() => {
    if (income === initial.income && !exemption) return initial;
    return engine && income ? estimate(engine, income, exemption) : null;
  }, [engine, income, exemption, initial]);

  // Result seen: 1.2 s after the last change, with an income entered.
  useEffect(() => {
    if (!touched.current || !p) return;
    const id = setTimeout(
      () =>
        track("medidor_completed", {
          income_band: incomeBand(p.income),
          full,
        }),
      1200,
    );
    return () => clearTimeout(id);
  }, [p, full]);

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
          value={income ? formatNumber(income) : ""}
          placeholder={formatNumber(initial.income)}
          onFocus={load}
          onChange={(e) => {
            touch();
            setIncome(digitsOnly(e.target.value));
          }}
          aria-describedby="ingreso-ayuda"
        />
      </div>
      <p id="ingreso-ayuda" className={s.help}>
        Lo que facturas en tu cuenta de cobro, antes de descuentos.
      </p>

      {full && (
        <fieldset className={s.choices}>
          <legend className={s.inputLabel}>¿Cotizas a pensión?</legend>
          {PENSION.map(({ value, label }) => (
            <label key={label} className={s.choice}>
              <input
                type="radio"
                name="pension"
                checked={exemption === value}
                onChange={() => {
                  touch();
                  setExemption(value);
                }}
              />
              <span>{label}</span>
            </label>
          ))}
        </fieldset>
      )}

      <div className={s.result} aria-live="polite" data-ph-mask>
        {!p ? (
          <p className={s.empty}>
            {!income
              ? "Escribe cuánto te pagan y aquí aparece tu planilla."
              : failed
                ? "No pudimos cargar el cálculo. Revisa tu conexión y vuelve a escribir el valor."
                : "Calculando tu planilla…"}
          </p>
        ) : (
          <>
            <div className={s.resultRow}>
              <span>
                {p.required ? "Tu planilla del mes" : "Si decides cotizar"}
              </span>
              <strong className="num">{formatCop(p.total)}</strong>
            </div>
            {!p.required && (
              <p className={`${s.optional} num`}>
                Si esto es todo lo que ganas, la ley no te obliga a cotizar: es
                menos de un salario mínimo ({formatCop(p.base.minimum)}).
              </p>
            )}
            {full && (
              <dl className={`${s.breakdownList} num`}>
                <div>
                  <dt>Base (IBC), {baseNote(p)}</dt>
                  <dd>{formatCop(p.base.amount)}</dd>
                </div>
                <div>
                  <dt>Salud {formatRate(p.health.rate)}</dt>
                  <dd>{formatCop(p.health.amount)}</dd>
                </div>
                {p.pension && (
                  <div>
                    <dt>Pensión {formatRate(p.pension.rate)}</dt>
                    <dd>{formatCop(p.pension.amount)}</dd>
                  </div>
                )}
                {p.solidarity > 0 && (
                  <div>
                    <dt>Fondo de solidaridad</dt>
                    <dd>{formatCop(p.solidarity)}</dd>
                  </div>
                )}
                <div>
                  <dt>ARL riesgo I, {formatRate(p.risk.rate)}</dt>
                  <dd>{formatCop(p.risk.amount)}</dd>
                </div>
              </dl>
            )}
            <div className={s.thresholdBlock}>
              <div className={s.resultRow}>
                <span>Tope DIAN 2026</span>
                <strong className="num">
                  {formatPercent(p.filing.progress)}
                </strong>
              </div>
              <div className={s.meterLight} aria-hidden="true">
                <span
                  style={{ inlineSize: formatPercent(p.filing.progress) }}
                />
              </div>
              <p className={`${s.thresholdText} num`}>
                {p.filing.exceeded
                  ? `Con ${formatCop(p.filing.annualIncome)} en el año pasas el tope de ${formatCop(p.filing.limit)}: te toca declarar. Declarar no siempre es pagar.`
                  : `Si sigues así, en el año sumas ${formatCop(p.filing.annualIncome)}. Te faltan ${formatCop(p.filing.remaining)} para tener que declarar por ingresos.`}
              </p>
            </div>
          </>
        )}
      </div>

      <p className={`${s.source} num`}>
        Estimación con la norma 2026: UVT {formatCop(initial.uvt)}, tope de{" "}
        {formatNumber(initial.filing.uvt)} UVT, base del{" "}
        {formatRate(initial.base.rate)} y ARL riesgo I.
      </p>
      {!full && (
        <a
          className={s.ctaAmber}
          href={`/medidor?ingreso=${income || initial.income}`}
        >
          Ver mi planilla completa
        </a>
      )}
    </div>
  );
}
