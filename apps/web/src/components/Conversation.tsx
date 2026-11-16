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
import { PAYMENT_SPLIT } from "./Split";
import { isCapableDevice } from "@/lib/device-capability";
import s from "./Conversation.module.css";

RuntimeLoader.setWasmUrl("/rive/rive.wasm");

const { contribution: p } = SAMPLE;
const QUESTIONS = [
  "¿Cuánto es mi planilla este mes?",
  "¿Cuánto me gané de verdad este mes?",
  "¿Cuánto llevo para la moto?",
];

/** Sample goal: the monthly set-aside from the split, seven months in a row, towards a motorbike. */
const GOAL = { total: 8_000_000, monthly: PAYMENT_SPLIT.goal, months: 7 };
const goalSaved = GOAL.monthly * GOAL.months;
const MONTH_NAMES = [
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
/** Month the goal is reached at the same pace, counting from November 2026. */
function goalDate() {
  const remaining = Math.ceil((GOAL.total - goalSaved) / GOAL.monthly);
  const m = 10 + remaining;
  return `${MONTH_NAMES[m % 12]} de ${2026 + Math.floor(m / 12)}`;
}
const POSTERS = [poster0, poster1, poster2];
const CYCLE_MS = 7600;

/** Every figure the phone shows comes from the tax rules. */
const VIEW_MODEL: Record<string, string> = {
  ["ingreso"]: formatCop(SAMPLE.income),
  ["planilla"]: formatCop(p.total),
  ["salud"]: formatCop(p.health),
  pension: formatCop(p.pension),
  arl: formatCop(p.arl),
  dian: formatCop(PAYMENT_SPLIT.tax),
  ["ganado"]: formatCop(SAMPLE.income - p.total - PAYMENT_SPLIT.tax),
  ["metaMes"]: formatCop(GOAL.monthly),
  ["metaLleva"]: formatCop(goalSaved),
  metaTotal: formatCop(GOAL.total),
  metaPct: formatPercent(goalSaved / GOAL.total),
  ["metaFecha"]: goalDate(),
};

/** Accessible text for each answer (the canvas is not read aloud). */
const ANSWERS = [
  `Con ${VIEW_MODEL["ingreso"]} de honorarios, tu planilla de noviembre es ${VIEW_MODEL["planilla"]}: salud ${VIEW_MODEL["salud"]}, pensión ${VIEW_MODEL.pension} y ARL ${VIEW_MODEL.arl}.`,
  `En noviembre entraron ${VIEW_MODEL["ingreso"]}. Menos la planilla, ${VIEW_MODEL["planilla"]}, y lo de la DIAN, ${VIEW_MODEL.dian}, te ganaste de verdad ${VIEW_MODEL["ganado"]}. De ahí, ${VIEW_MODEL["metaMes"]} van a tu moto.`,
  `Este mes apartaste ${VIEW_MODEL["metaMes"]} para la moto. Llevas ${VIEW_MODEL["metaLleva"]} de ${VIEW_MODEL.metaTotal} (${VIEW_MODEL.metaPct}). A este ritmo, la tienes en ${VIEW_MODEL["metaFecha"]}.`,
];

function Phone({ active, visible }: { active: number; visible: boolean }) {
  const { rive, RiveComponent } = useRive({
    src: "/rive/sereno.riv",
    artboard: "Chat",
    stateMachine: "Chat",
    autoplay: false,
    autoBind: true,
    layout: new Layout({ fit: Fit.Contain, alignment: Alignment.Center }),
  });
  const started = useRef(false);

  useEffect(() => {
    const vmi = rive?.viewModelInstance;
    if (!rive || !vmi || started.current) return;
    started.current = true;
    for (const [k, v] of Object.entries(VIEW_MODEL)) {
      const prop = vmi.string(k);
      if (prop) prop.value = v;
    }
    const progress = vmi.number("metaAvance");
    if (progress) progress.value = goalSaved / GOAL.total;
    const q = vmi.number("pregunta");
    if (q) q.value = -1;
  }, [rive]);

  // Each question change passes through the blank state so the scene replays in full.
  useEffect(() => {
    const q = rive?.viewModelInstance?.number("pregunta");
    if (!rive || !q || !visible) return;
    rive.play();
    q.value = -1;
    const raf = requestAnimationFrame(() =>
      requestAnimationFrame(() => (q.value = active)),
    );
    return () => cancelAnimationFrame(raf);
  }, [rive, active, visible]);

  useEffect(() => {
    if (rive && !visible) rive.pause();
  }, [rive, visible]);

  return <RiveComponent className={s.canvas} aria-hidden="true" />;
}

export function Conversation({ titleId }: { titleId: string }) {
  const [active, setActive] = useState(0);
  const [chosen, setChosen] = useState(false);
  const [rich, setRich] = useState(false);
  const [visible, setVisible] = useState(false);
  const ref = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const id = requestAnimationFrame(() =>
      setRich(isCapableDevice({ allowMobile: true })),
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

  // Rotates on its own until someone picks a question, then stays on it.
  useEffect(() => {
    if (!visible || chosen || !rich) return;
    const t = setInterval(
      () => setActive((a) => (a + 1) % QUESTIONS.length),
      CYCLE_MS,
    );
    return () => clearInterval(t);
  }, [visible, chosen, rich]);

  const choose = useCallback((k: number) => {
    setChosen(true);
    setActive(-1);
    requestAnimationFrame(() => setActive(k));
  }, []);

  const shown = active < 0 ? 0 : active;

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
          {QUESTIONS.map((q, k) => (
            <button
              key={q}
              className={s.q}
              aria-pressed={k === shown}
              onClick={() => choose(k)}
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
          {ANSWERS[shown]}
        </p>
      </div>

      <div className={s.phone}>
        {rich ? (
          <Phone active={active < 0 ? -1 : active} visible={visible} />
        ) : (
          <Image
            src={POSTERS[shown]}
            alt=""
            sizes="(max-width: 900px) 90vw, 440px"
            className={s.poster}
          />
        )}
      </div>
    </div>
  );
}
