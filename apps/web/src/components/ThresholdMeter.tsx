"use client";

import {
  useEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { track, incomeBand } from "@/lib/analytics";
import {
  RULES,
  estimate,
  type Engine,
  type Estimate,
  type PensionExemption,
  type Year,
  yearOf,
} from "@/lib/estimate";
import {
  formatCop,
  formatNumber,
  formatPercent,
  formatRate,
} from "@/lib/format";
import { loadEngine } from "@/lib/load-engine";
import { keepIncome, takeIncome } from "@/lib/meter-income";
import s from "./Sections.module.css";

const digitsOnly = (v: string) =>
  Number(v.replace(/\D/g, "").slice(0, 10)) || 0;

const PENSION: { value: PensionExemption | null; label: string }[] = [
  { value: null, label: "Sí" },
  { value: "pensioner", label: "No, tengo pensión de vejez o invalidez" },
  {
    value: "qualified",
    label: "No, ya cumplí los requisitos para pensionarme",
  },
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

function filingNote({ year, filing }: Estimate) {
  const annual = formatCop(filing.annualIncome);
  const limit = formatCop(filing.limit);
  const remaining = formatCop(filing.remaining);
  if (filing.year !== year) {
    const pending = `Para ${year} será más bajo (Ley 2646 de 2026) y falta que la DIAN fije la UVT.`;
    return filing.exceeded
      ? `En un año así sumas ${annual}: pasas el tope de ${filing.year}, que es ${limit}. ${pending}`
      : `En un año así sumas ${annual}. Te faltan ${remaining} para el tope de ingresos de ${filing.year}. ${pending}`;
  }
  return filing.exceeded
    ? `Con ${annual} en un año pasas el tope de ${limit}: te toca declarar. Declarar no siempre es pagar.`
    : `En un año así sumas ${annual}. Te faltan ${remaining} para tener que declarar por ingresos.`;
}

/** Whoever comes back to a page left open sees the rules of today. */
function onReturn(check: () => void) {
  document.addEventListener("visibilitychange", check);
  return () => document.removeEventListener("visibilitychange", check);
}

type Props = {
  full?: boolean;
  /** Worked out when the page is built: the engine is only downloaded by who uses the meter. */
  samples: Record<Year, Estimate>;
};

/** Contribution and DIAN threshold meter: a teaser on the home page, the full breakdown on /medidor. */
export function ThresholdMeter({ full = false, samples }: Props) {
  // The page may have been built before the year changed: the browser says which one it is.
  const year = useSyncExternalStore<Year>(
    onReturn,
    () => yearOf(new Date()),
    () => 2026,
  );
  const initial = samples[year];
  const [income, setIncome] = useState(initial.income);
  const [exemption, setExemption] = useState<PensionExemption | null>(null);
  const [engine, setEngine] = useState<Engine | null>(null);
  const [failed, setFailed] = useState(false);
  const touched = useRef(false);
  const form = useRef<HTMLDivElement>(null);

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
    return engine && income ? estimate(engine, year, income, exemption) : null;
  }, [engine, year, income, exemption, initial]);

  // What was typed or picked before React took over, or restored by the browser, or typed on the
  // home page.
  useEffect(() => {
    const id = requestAnimationFrame(() => {
      const [typed, ...choices] = form.current!.querySelectorAll("input");
      const picked = PENSION[choices.findIndex((c) => c.checked)]?.value;
      const shown = digitsOnly(typed.value);
      const wanted =
        shown === initial.income ? (full && takeIncome()) || shown : shown;
      if (wanted === initial.income && !picked) return;
      setIncome(wanted);
      setExemption(picked ?? null);
      loadEngine().then(
        (loaded) => setEngine(() => loaded),
        () => setFailed(true),
      );
    });
    return () => cancelAnimationFrame(id);
  }, [full, initial.income]);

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
    // Neither analytics nor recordings see what is typed, picked or answered here.
    <div
      ref={form}
      className={`ph-no-capture ${s.meter} ${full ? s.meterFull : ""}`}
    >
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

      <div className={s.result} aria-live="polite">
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
                Si esto es todo lo que ganas, la ley no te obliga a pagar salud
                ni pensión: es menos de un salario mínimo (
                {formatCop(p.base.minimum)}).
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
                <span>Tope DIAN {p.filing.year}</span>
                <strong className="num">
                  {formatPercent(p.filing.progress)}
                </strong>
              </div>
              <div className={s.meterLight} aria-hidden="true">
                <span
                  style={{ inlineSize: formatPercent(p.filing.progress) }}
                />
              </div>
              <p className={`${s.thresholdText} num`}>{filingNote(p)}</p>
            </div>
          </>
        )}
      </div>

      <p className={`${s.source} num`}>
        Estimación con la norma {RULES[year].name}: base del{" "}
        {formatRate(initial.base.rate)} y ARL riesgo I. Tope de{" "}
        {formatNumber(initial.filing.uvt)} UVT de {initial.filing.year}, a{" "}
        {formatCop(initial.uvt)} cada una.
      </p>
      {!full && (
        <a
          className={s.ctaAmber}
          href="/medidor"
          onClick={() => {
            if (income) keepIncome(income);
            track("medidor_opened");
          }}
        >
          Ver mi planilla completa
        </a>
      )}
    </div>
  );
}
