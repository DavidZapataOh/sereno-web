"use client";

import { useEffect, useMemo, useRef, useState } from "react";
import { evento, rangoIngreso } from "@/lib/analitica";
import {
  EJEMPLO_INGRESO,
  UVT_2026,
  SMMLV_2026,
  pesos,
  planilla,
  porcentaje,
  topeDian,
} from "@/lib/norma";
import s from "./Sections.module.css";

const soloDigitos = (v: string) =>
  Number(v.replace(/\D/g, "").slice(0, 10)) || 0;
const fmt = new Intl.NumberFormat("es-CO");

type Props = { completo?: boolean; inicial?: number };

/** Medidor de planilla y tope DIAN. En la landing es el teaser; en /medidor muestra el desglose completo. */
export function Medidor({
  completo = false,
  inicial = EJEMPLO_INGRESO,
}: Props) {
  const [ingreso, setIngreso] = useState(inicial);
  const tocado = useRef(false);

  // Resultado visto: 1,2 s después del último cambio, con el ingreso en rango.
  useEffect(() => {
    if (!tocado.current || !ingreso) return;
    const id = setTimeout(
      () =>
        evento("medidor_completed", {
          rango_ingreso: rangoIngreso(ingreso),
          completo,
        }),
      1200,
    );
    return () => clearTimeout(id);
  }, [ingreso, completo]);
  const p = useMemo(() => planilla(ingreso), [ingreso]);
  const t = useMemo(() => topeDian(ingreso), [ingreso]);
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
              evento("medidor_started", { completo });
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
              <strong className="num">{pesos(p.total)}</strong>
            </div>
            {completo && (
              <dl className={`${s.breakdownList} num`}>
                <div>
                  <dt>Base (IBC){bajoMinimo ? ", mínimo legal" : ", 40%"}</dt>
                  <dd>{pesos(p.ibc)}</dd>
                </div>
                <div>
                  <dt>Salud 12,5%</dt>
                  <dd>{pesos(p.salud)}</dd>
                </div>
                <div>
                  <dt>Pensión 16%</dt>
                  <dd>{pesos(p.pension)}</dd>
                </div>
                {p.solidaridad > 0 && (
                  <div>
                    <dt>Fondo de solidaridad</dt>
                    <dd>{pesos(p.solidaridad)}</dd>
                  </div>
                )}
                <div>
                  <dt>ARL riesgo I, 0,522%</dt>
                  <dd>{pesos(p.arl)}</dd>
                </div>
              </dl>
            )}
            <div className={s.topeBlock}>
              <div className={s.resultRow}>
                <span>Tope DIAN 2026</span>
                <strong className="num">{porcentaje(t.avance)}</strong>
              </div>
              <div className={s.meterLight} aria-hidden="true">
                <span style={{ inlineSize: porcentaje(t.avance) }} />
              </div>
              <p className={`${s.topeText} num`}>
                {t.pasaste
                  ? `Con ${pesos(t.anual)} en el año pasas el tope de ${pesos(t.tope)}: te toca declarar. Declarar no siempre es pagar.`
                  : `Si sigues así, en el año sumas ${pesos(t.anual)}. Te faltan ${pesos(t.faltan)} para tener que declarar.`}
              </p>
            </div>
          </>
        )}
      </div>

      <p className={`${s.source} num`}>
        Estimación con la norma 2026: UVT {pesos(UVT_2026)}, tope de 1.400 UVT,
        base del 40% y ARL riesgo I.
      </p>
      {!completo && (
        <a
          className={s.ctaAmber}
          href={`/medidor?ingreso=${ingreso || EJEMPLO_INGRESO}`}
        >
          Ver mi planilla completa
        </a>
      )}
    </div>
  );
}
