"use client";

import Image from "next/image";
import dynamic from "next/dynamic";
import { useCallback, useEffect, useRef, useState } from "react";
import poster0 from "../../assets/rive/chat-poster-0.webp";
import poster1 from "../../assets/rive/chat-poster-1.webp";
import poster2 from "../../assets/rive/chat-poster-2.webp";
import start1x from "../../assets/rive/chat-start-1x.webp";
import start2x from "../../assets/rive/chat-start-2x.webp";
import start3x from "../../assets/rive/chat-start-3x.webp";
import type { ChatBindings } from "@/lib/rive-bindings";
import { afterLoadIdle } from "@/lib/after-load";
import { isCapableDevice } from "@/lib/device-capability";
import s from "./Conversation.module.css";

const ChatScene = dynamic(() => import("./ChatScene"), { ssr: false });

const QUESTIONS = [
  "¿Cuánto es mi planilla este mes?",
  "¿Cuánto me gané de verdad este mes?",
  "¿Cuánto llevo para la moto?",
];

const POSTERS = [poster0, poster1, poster2];
const CYCLE_MS = 7600;

/** Accessible text for each answer (the canvas is not read aloud). */
const answers = ({ strings: v }: ChatBindings) => [
  `Con ${v.income} de honorarios, tu planilla de noviembre es ${v.contribution}: salud ${v.health}, pensión ${v.pension} y ARL ${v.arl}.`,
  `En noviembre entraron ${v.income}. Menos la planilla, ${v.contribution}, y lo de la DIAN, ${v.tax}, te ganaste de verdad ${v.earned}. De ahí, ${v.goalMonthly} van a tu moto.`,
  `Este mes apartaste ${v.goalMonthly} para la moto. Llevas ${v.goalSaved} de ${v.goalTotal} (${v.goalPercent}). A este ritmo, la tienes en ${v.goalDate}.`,
];

export function Conversation({
  bindings,
  titleId,
}: {
  bindings: ChatBindings;
  titleId: string;
}) {
  const [active, setActive] = useState(0);
  const [chosen, setChosen] = useState(false);
  const [rich, setRich] = useState(false);
  const [visible, setVisible] = useState(false);
  const [near, setNear] = useState(false);
  const [loaded, setLoaded] = useState(false);
  const [ready, setReady] = useState(false);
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

  // The scene loads once the page has loaded and the phone is about a screen away; until it
  // has drawn, the poster stays.
  useEffect(() => {
    const el = ref.current;
    if (!rich || !el) return;
    const io = new IntersectionObserver(
      ([e]) => {
        if (!e.isIntersecting) return;
        setNear(true);
        io.disconnect();
      },
      { rootMargin: "100% 0px" },
    );
    io.observe(el);
    const cancel = afterLoadIdle(() => setLoaded(true));
    return () => {
      io.disconnect();
      cancel();
    };
  }, [rich]);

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
          {answers(bindings)[shown]}
        </p>
      </div>

      <div className={s.phone}>
        {/* Where the scene will run, its first frame stands in so Rive takes over without a jump
            (lossless, so the image optimizer must not re-encode it); elsewhere the answers do. */}
        {!ready &&
          (rich ? (
            // eslint-disable-next-line @next/next/no-img-element
            <img
              src={start1x.src}
              srcSet={`${start1x.src} 440w, ${start2x.src} 880w, ${start3x.src} 1320w`}
              sizes="(max-width: 900px) 380px, 400px"
              alt=""
              loading="lazy"
              decoding="async"
              className={s.poster}
            />
          ) : (
            <Image
              src={POSTERS[shown]}
              alt=""
              sizes="(max-width: 900px) 90vw, 440px"
              className={s.poster}
            />
          ))}
        {rich && near && loaded && (
          <ChatScene
            bindings={bindings}
            className={`${s.canvas} ${ready ? "" : s.pending}`}
            active={active < 0 ? -1 : active}
            visible={visible}
            onReady={() => setReady(true)}
          />
        )}
      </div>
    </div>
  );
}
