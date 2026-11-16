"use client";

import { useId, useRef, useState, type KeyboardEvent } from "react";
import s from "./Sections.module.css";

const PERFILES = [
  {
    id: "cobro",
    tab: "Con cuenta de cobro",
    texto:
      "Te decimos cuánto es tu planilla del mes y de qué base sale, antes de radicar la cuenta de cobro.",
    href: "/medidor?perfil=contratista",
    cta: "Calcular mi planilla",
  },
  {
    id: "negocio",
    tab: "Tengo negocio propio",
    texto:
      "Sabes cuánto vendiste. ¿Sabes cuánto ganaste? Sereno te lo dice cada mes, separado de tu plata personal.",
    href: "#avisame",
    cta: "Avísame cuando esté",
  },
  {
    id: "primera",
    tab: "Es mi primera declaración",
    texto:
      "Con lo que te pagan al mes te decimos si llegas al tope para declarar. Declarar no siempre es pagar.",
    href: "/medidor?perfil=primerizo",
    cta: "Ver si me toca declarar",
  },
  {
    id: "dolares",
    tab: "En dólares",
    texto:
      "Cada pago en dólares convertido a pesos, con lo que te toca apartar. Lo estamos terminando; te avisamos cuando esté.",
    href: "#avisame",
    cta: "Avísame cuando esté",
  },
] as const;

export function Perfiles() {
  const [activo, setActivo] = useState(0);
  const base = useId();
  const tabs = useRef<(HTMLButtonElement | null)[]>([]);

  function onKey(e: KeyboardEvent<HTMLDivElement>) {
    const dir = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
    if (!dir) return;
    e.preventDefault();
    const next = (activo + dir + PERFILES.length) % PERFILES.length;
    setActivo(next);
    tabs.current[next]?.focus();
  }

  const p = PERFILES[activo];

  return (
    <div className={s.perfiles}>
      <div
        className={s.tablist}
        role="tablist"
        aria-label="¿Cómo te pagan?"
        onKeyDown={onKey}
      >
        {PERFILES.map((x, i) => (
          <button
            key={x.id}
            ref={(el) => {
              tabs.current[i] = el;
            }}
            role="tab"
            id={`${base}-t-${x.id}`}
            aria-selected={i === activo}
            aria-controls={`${base}-p`}
            tabIndex={i === activo ? 0 : -1}
            className={s.tab}
            onClick={() => setActivo(i)}
          >
            {x.tab}
          </button>
        ))}
      </div>
      <div
        key={p.id}
        id={`${base}-p`}
        role="tabpanel"
        aria-labelledby={`${base}-t-${p.id}`}
        className={s.panel}
      >
        <p className={s.panelText}>{p.texto}</p>
        <a className={s.panelLink} href={p.href}>
          {p.cta}
          <svg viewBox="0 0 20 20" aria-hidden="true" className={s.arrow}>
            <path
              d="M4 10h11m-4.5-4.5L15 10l-4.5 4.5"
              fill="none"
              stroke="currentColor"
              strokeWidth="1.8"
              strokeLinecap="round"
              strokeLinejoin="round"
            />
          </svg>
        </a>
      </div>
    </div>
  );
}
