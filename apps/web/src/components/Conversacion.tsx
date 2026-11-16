"use client";

import Image from "next/image";
import { useCallback, useEffect, useRef, useState } from "react";
import {
  useRive,
  Layout,
  Fit,
  Alignment,
  RuntimeLoader,
} from "@rive-app/react-canvas";
import poster0 from "../../assets/rive/chat-poster-0.webp";
import poster1 from "../../assets/rive/chat-poster-1.webp";
import poster2 from "../../assets/rive/chat-poster-2.webp";
import { SAMPLE, formatCop, formatPercent } from "@/lib/tax-rules";
import { REPARTO } from "./Split";
import { equipoCapaz } from "@/lib/capaz";
import s from "./Conversacion.module.css";

RuntimeLoader.setWasmUrl("/rive/rive.wasm");

const { contribution: p } = SAMPLE;
const PREGUNTAS = [
  "¿Cuánto es mi planilla este mes?",
  "¿Cuánto me gané de verdad este mes?",
  "¿Cuánto llevo para la moto?",
];

/** Meta de ejemplo: lo que se aparta cada mes en el reparto, siete meses seguidos, hacia una moto. */
const META = { total: 8_000_000, mensual: REPARTO.meta, meses: 7 };
const metaLleva = META.mensual * META.meses;
const MESES = [
  "enero",
  "febrero",
  "marzo",
  "abril",
  "mayo",
  "junio",
  "julio",
  "agosto",
  "septiembre",
  "octubre",
  "noviembre",
  "diciembre",
];
/** Mes en que se completa la meta al mismo ritmo, contando desde noviembre de 2026. */
function fechaMeta() {
  const faltan = Math.ceil((META.total - metaLleva) / META.mensual);
  const m = 10 + faltan;
  return `${MESES[m % 12]} de ${2026 + Math.floor(m / 12)}`;
}
const POSTERS = [poster0, poster1, poster2];
const CICLO_MS = 7600;

/** Todo lo que el teléfono muestra con cifras sale de la norma. */
const DATOS: Record<string, string> = {
  ingreso: formatCop(SAMPLE.income),
  planilla: formatCop(p.total),
  salud: formatCop(p.health),
  pension: formatCop(p.pension),
  arl: formatCop(p.arl),
  dian: formatCop(REPARTO.dian),
  ganado: formatCop(SAMPLE.income - p.total - REPARTO.dian),
  metaMes: formatCop(META.mensual),
  metaLleva: formatCop(metaLleva),
  metaTotal: formatCop(META.total),
  metaPct: formatPercent(metaLleva / META.total),
  metaFecha: fechaMeta(),
};

/** Descripción accesible de cada respuesta (el lienzo no se lee en voz alta). */
const RESPUESTAS = [
  `Con ${DATOS.ingreso} de honorarios, tu planilla de noviembre es ${DATOS.planilla}: salud ${DATOS.salud}, pensión ${DATOS.pension} y ARL ${DATOS.arl}.`,
  `En noviembre entraron ${DATOS.ingreso}. Menos la planilla, ${DATOS.planilla}, y lo de la DIAN, ${DATOS.dian}, te ganaste de verdad ${DATOS.ganado}. De ahí, ${DATOS.metaMes} van a tu moto.`,
  `Este mes apartaste ${DATOS.metaMes} para la moto. Llevas ${DATOS.metaLleva} de ${DATOS.metaTotal} (${DATOS.metaPct}). A este ritmo, la tienes en ${DATOS.metaFecha}.`,
];

function Telefono({ activa, visible }: { activa: number; visible: boolean }) {
  const { rive, RiveComponent } = useRive({
    src: "/rive/sereno.riv",
    artboard: "Chat",
    stateMachine: "Chat",
    autoplay: false,
    autoBind: true,
    layout: new Layout({ fit: Fit.Contain, alignment: Alignment.Center }),
  });
  const listo = useRef(false);

  useEffect(() => {
    const vmi = rive?.viewModelInstance;
    if (!rive || !vmi || listo.current) return;
    listo.current = true;
    for (const [k, v] of Object.entries(DATOS)) {
      const prop = vmi.string(k);
      if (prop) prop.value = v;
    }
    const avance = vmi.number("metaAvance");
    if (avance) avance.value = metaLleva / META.total;
    const q = vmi.number("pregunta");
    if (q) q.value = -1;
  }, [rive]);

  // Cada cambio de pregunta pasa por el estado en blanco para que la escena se repita completa.
  useEffect(() => {
    const q = rive?.viewModelInstance?.number("pregunta");
    if (!rive || !q || !visible) return;
    rive.play();
    q.value = -1;
    const raf = requestAnimationFrame(() =>
      requestAnimationFrame(() => (q.value = activa)),
    );
    return () => cancelAnimationFrame(raf);
  }, [rive, activa, visible]);

  useEffect(() => {
    if (rive && !visible) rive.pause();
  }, [rive, visible]);

  return <RiveComponent className={s.canvas} aria-hidden="true" />;
}

export function Conversacion({ titleId }: { titleId: string }) {
  const [activa, setActiva] = useState(0);
  const [elegida, setElegida] = useState(false);
  const [rico, setRico] = useState(false);
  const [visible, setVisible] = useState(false);
  const ref = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const id = requestAnimationFrame(() =>
      setRico(equipoCapaz({ permitirMovil: true })),
    );
    return () => cancelAnimationFrame(id);
  }, []);

  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const io = new IntersectionObserver(([e]) => setVisible(e.isIntersecting), {
      threshold: 0.35,
    });
    io.observe(el);
    return () => io.disconnect();
  }, []);

  // Mientras nadie elija, la conversación rota sola; al tocar una pregunta, se queda en ella.
  useEffect(() => {
    if (!visible || elegida || !rico) return;
    const t = setInterval(
      () => setActiva((a) => (a + 1) % PREGUNTAS.length),
      CICLO_MS,
    );
    return () => clearInterval(t);
  }, [visible, elegida, rico]);

  const elegir = useCallback((k: number) => {
    setElegida(true);
    setActiva(-1);
    requestAnimationFrame(() => setActiva(k));
  }, []);

  const mostrada = activa < 0 ? 0 : activa;

  return (
    <div className={s.wrap} ref={ref}>
      <div className={s.copy}>
        <h2 id={titleId} className={s.h2}>
          Así te contesta Sereno
        </h2>
        <p className={s.body}>
          Respuestas cortas, en pesos y con la cuenta a la vista. Toca una
          pregunta.
        </p>
        <div
          className={s.questions}
          role="group"
          aria-label="Preguntas de ejemplo"
        >
          {PREGUNTAS.map((q, k) => (
            <button
              key={q}
              className={s.q}
              aria-pressed={k === mostrada}
              onClick={() => elegir(k)}
            >
              <span>{q}</span>
              <svg viewBox="0 0 20 20" aria-hidden="true">
                <path
                  d="M4 10h11m-4.5-4.5L15 10l-4.5 4.5"
                  fill="none"
                  stroke="currentColor"
                  strokeWidth="1.8"
                  strokeLinecap="round"
                  strokeLinejoin="round"
                />
              </svg>
            </button>
          ))}
        </div>
        <p className={s.note}>Ejemplo con datos ficticios y la norma 2026.</p>
        <p className="sr-only" aria-live="polite">
          {RESPUESTAS[mostrada]}
        </p>
      </div>

      <div className={s.phone}>
        {rico ? (
          <Telefono activa={activa < 0 ? -1 : activa} visible={visible} />
        ) : (
          <Image
            src={POSTERS[mostrada]}
            alt=""
            sizes="(max-width: 900px) 90vw, 440px"
            className={s.poster}
          />
        )}
      </div>
    </div>
  );
}
