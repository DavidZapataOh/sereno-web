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
import { equipoCapaz } from "@/lib/capaz";
import { Split, REPARTO } from "./Split";
import s from "./Sections.module.css";

RuntimeLoader.setWasmUrl("/rive/rive.wasm");

const DATOS: Record<string, string> = {
  total: formatCop(SAMPLE.income),
  tuya: formatCop(REPARTO.tuya),
  planilla: formatCop(REPARTO.planilla),
  dian: formatCop(REPARTO.dian),
  meta: formatCop(REPARTO.meta),
};

/** Progreso 0-1: empieza con la tarjeta ya entera a la vista y termina cuando su borde superior llega al 20% de la ventana. */
function progresoDe(el: HTMLElement) {
  const r = el.getBoundingClientRect();
  const vh = window.innerHeight;
  return Math.min(1, Math.max(0, (vh * 0.62 - r.top) / (vh * 0.42)));
}

function Escena({ host }: { host: React.RefObject<HTMLDivElement | null> }) {
  const { rive, RiveComponent } = useRive({
    src: "/rive/sereno.riv",
    artboard: "Split",
    stateMachine: "Split",
    autoplay: true,
    autoBind: true,
    layout: new Layout({ fit: Fit.Contain, alignment: Alignment.Center }),
  });
  const listo = useRef(false);

  useEffect(() => {
    const vmi = rive?.viewModelInstance;
    const el = host.current;
    if (!rive || !vmi || !el || listo.current) return;
    listo.current = true;
    for (const [k, v] of Object.entries(DATOS)) {
      const prop = vmi.string(k);
      if (prop) prop.value = v;
    }
    const prog = vmi.number("progreso");
    if (!prog) return;
    let raf = 0;
    const update = () => {
      raf = 0;
      prog.value = progresoDe(el);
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

/** El reparto del pago: en Rive y guiado por el scroll en equipos capaces; en HTML en los demás. */
export function SplitRive() {
  const [rico, setRico] = useState(false);
  const host = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const id = requestAnimationFrame(() =>
      setRico(equipoCapaz({ permitirMovil: false })),
    );
    return () => cancelAnimationFrame(id);
  }, []);

  if (!rico) return <Split />;
  return (
    <figure
      className={s.splitRive}
      aria-label="Ejemplo de cómo se reparte un pago"
    >
      <div ref={host} className={s.splitStage}>
        <Escena host={host} />
      </div>
      <p className="sr-only">
        Te pagaron {DATOS.total}: tuya {DATOS.tuya}, planilla {DATOS.planilla},
        para la DIAN {DATOS.dian} y meta {DATOS.meta}.
      </p>
      <figcaption className={s.splitCaption}>
        La planilla sale de la norma 2026. Lo de la DIAN y la meta lo decides
        tú; Sereno nunca mueve tu plata.
      </figcaption>
    </figure>
  );
}
