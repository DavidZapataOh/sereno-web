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
import { chatBindings } from "@/lib/rive-bindings";
import { isCapableDevice } from "@/lib/device-capability";
import s from "./Conversation.module.css";

RuntimeLoader.setWasmUrl("/rive/rive.wasm");

const QUESTIONS = [
  "¿Cuánto es mi planilla este mes?",
  "¿Cuánto me gané de verdad este mes?",
  "¿Cuánto llevo para la moto?",
];

const POSTERS = [poster0, poster1, poster2];
const CYCLE_MS = 7600;

const { strings: v } = chatBindings;
const QUESTION: keyof typeof chatBindings.numbers = "question";

/** Accessible text for each answer (the canvas is not read aloud). */
const ANSWERS = [
  `Con ${v.income} de honorarios, tu planilla de noviembre es ${v.contribution}: salud ${v.health}, pensión ${v.pension} y ARL ${v.arl}.`,
  `En noviembre entraron ${v.income}. Menos la planilla, ${v.contribution}, y lo de la DIAN, ${v.tax}, te ganaste de verdad ${v.earned}. De ahí, ${v.goalMonthly} van a tu moto.`,
  `Este mes apartaste ${v.goalMonthly} para la moto. Llevas ${v.goalSaved} de ${v.goalTotal} (${v.goalPercent}). A este ritmo, la tienes en ${v.goalDate}.`,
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
    for (const [k, value] of Object.entries(chatBindings.strings)) {
      const prop = vmi.string(k);
      if (prop) prop.value = value;
    }
    for (const [k, value] of Object.entries(chatBindings.numbers)) {
      const prop = vmi.number(k);
      if (prop) prop.value = value;
    }
  }, [rive]);

  // Each question change passes through the blank state so the scene replays in full.
  useEffect(() => {
    const q = rive?.viewModelInstance?.number(QUESTION);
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
