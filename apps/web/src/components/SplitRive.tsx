"use client";

import { useEffect, useRef, useState } from "react";
import {
  useRive,
  Layout,
  Fit,
  Alignment,
  RuntimeLoader,
} from "@rive-app/react-canvas";
import { SAMPLE, formatCop } from "@/lib/tax-rules";
import { isCapableDevice } from "@/lib/device-capability";
import { Split, PAYMENT_SPLIT } from "./Split";
import s from "./Sections.module.css";

RuntimeLoader.setWasmUrl("/rive/rive.wasm");

const VIEW_MODEL: Record<string, string> = {
  total: formatCop(SAMPLE.income),
  ["tuya"]: formatCop(PAYMENT_SPLIT.yours),
  ["planilla"]: formatCop(PAYMENT_SPLIT.contribution),
  dian: formatCop(PAYMENT_SPLIT.tax),
  meta: formatCop(PAYMENT_SPLIT.goal),
};

/** 0-1: starts once the whole card is in view and ends when its top edge reaches 20% of the viewport. */
function progressOf(el: HTMLElement) {
  const r = el.getBoundingClientRect();
  const vh = window.innerHeight;
  return Math.min(1, Math.max(0, (vh * 0.62 - r.top) / (vh * 0.42)));
}

function Scene({ host }: { host: React.RefObject<HTMLDivElement | null> }) {
  const { rive, RiveComponent } = useRive({
    src: "/rive/sereno.riv",
    artboard: "Split",
    stateMachine: "Split",
    autoplay: true,
    autoBind: true,
    layout: new Layout({ fit: Fit.Contain, alignment: Alignment.Center }),
  });
  const started = useRef(false);

  useEffect(() => {
    const vmi = rive?.viewModelInstance;
    const el = host.current;
    if (!rive || !vmi || !el || started.current) return;
    started.current = true;
    for (const [k, v] of Object.entries(VIEW_MODEL)) {
      const prop = vmi.string(k);
      if (prop) prop.value = v;
    }
    const prog = vmi.number("progreso");
    if (!prog) return;
    let raf = 0;
    const update = () => {
      raf = 0;
      prog.value = progressOf(el);
    };
    const onScroll = () => {
      if (!raf) raf = requestAnimationFrame(update);
    };
    update();
    window.addEventListener("scroll", onScroll, { passive: true });
    window.addEventListener("resize", onScroll);
    return () => {
      window.removeEventListener("scroll", onScroll);
      window.removeEventListener("resize", onScroll);
      cancelAnimationFrame(raf);
    };
  }, [rive, host]);

  return <RiveComponent className={s.splitCanvas} aria-hidden="true" />;
}

/** The payment split: Rive driven by scroll on capable devices, HTML elsewhere. */
export function SplitRive() {
  const [rich, setRich] = useState(false);
  const host = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const id = requestAnimationFrame(() =>
      setRich(isCapableDevice({ allowMobile: false })),
    );
    return () => cancelAnimationFrame(id);
  }, []);

  if (!rich) return <Split />;
  return (
    <figure
      className={s.splitRive}
      aria-label="Ejemplo de cómo se reparte un pago"
    >
      <div ref={host} className={s.splitStage}>
        <Scene host={host} />
      </div>
      <p className="sr-only">
        {`Te pagaron ${VIEW_MODEL.total}: tuya ${VIEW_MODEL["tuya"]}, planilla ${VIEW_MODEL["planilla"]}, para la DIAN ${VIEW_MODEL.dian} y meta ${VIEW_MODEL.meta}.`}
      </p>
      <figcaption className={s.splitCaption}>
        La planilla sale de la norma 2026. Lo de la DIAN y la meta lo decides
        tú; Sereno nunca mueve tu plata.
      </figcaption>
    </figure>
  );
}
