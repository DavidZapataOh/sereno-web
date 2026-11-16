"use client";

import { useEffect, useRef, useState } from "react";
import {
  useRive,
  Layout,
  Fit,
  Alignment,
  RuntimeLoader,
} from "@rive-app/react-canvas";
import { SAMPLE, UVT_2026, formatCop, formatPercent } from "@/lib/tax-rules";
import { equipoCapaz } from "@/lib/capaz";
import s from "./Hero.module.css";

RuntimeLoader.setWasmUrl("/rive/rive.wasm");

const { contribution: p, threshold: tope } = SAMPLE;

/** Valores que la escena muestra: salen de la norma, nunca escritos a mano en el .riv. */
const DATOS: Record<string, string> = {
  planilla: formatCop(p.total),
  desglose: `Salud ${formatCop(p.health)} · Pensión ${formatCop(p.pension)} · ARL ${formatCop(p.arl)}`,
  avanceTexto: formatPercent(tope.progress),
  faltan: `Te faltan ${formatCop(tope.remaining)}`,
  fuente: `UVT 2026 = ${formatCop(UVT_2026)}`,
};

function Escena({ onReady }: { onReady: () => void }) {
  const { rive, RiveComponent } = useRive({
    src: "/rive/sereno.riv",
    artboard: "Hero",
    stateMachine: "Hero",
    // En pausa: la entrada arranca cuando el hilo principal ya está libre, así no salta cuadros.
    autoplay: false,
    autoBind: true,
    layout: new Layout({ fit: Fit.Contain, alignment: Alignment.TopLeft }),
  });
  const iniciado = useRef(false);
  const avisar = useRef(onReady);
  useEffect(() => {
    avisar.current = onReady;
  }, [onReady]);

  useEffect(() => {
    const vmi = rive?.viewModelInstance;
    if (!rive || !vmi || iniciado.current) return;
    iniciado.current = true;
    for (const [k, v] of Object.entries(DATOS)) {
      const prop = vmi.string(k);
      if (prop) prop.value = v;
    }
    const avance = vmi.number("avance");
    if (avance) avance.value = tope.progress;
    let t = 0;
    const raf = requestAnimationFrame(() =>
      requestAnimationFrame(() => {
        avisar.current();
        t = window.setTimeout(() => rive.play(), 120);
      }),
    );
    return () => {
      cancelAnimationFrame(raf);
      clearTimeout(t);
    };
  }, [rive]);

  return <RiveComponent className={s.riveCanvas} aria-hidden="true" />;
}

/** Monta la escena Rive encima de las tarjetas HTML y las reemplaza cuando está lista. */
export function HeroRive() {
  const [montar, setMontar] = useState(false);
  const [lista, setLista] = useState(false);

  useEffect(() => {
    const root = document.documentElement;
    if (!equipoCapaz()) {
      root.classList.remove("rive-pending");
      return;
    }
    // Si Rive no está listo a tiempo, vuelven las tarjetas HTML.
    const fallback = setTimeout(
      () => root.classList.remove("rive-pending"),
      3500,
    );
    const w = window as Window & {
      requestIdleCallback?: (cb: () => void, o?: { timeout: number }) => number;
    };
    const go = () => setMontar(true);
    if (w.requestIdleCallback) w.requestIdleCallback(go, { timeout: 600 });
    else setTimeout(go, 200);
    return () => clearTimeout(fallback);
  }, []);

  useEffect(() => {
    if (lista) document.documentElement.classList.add("rive-ready");
  }, [lista]);

  if (!montar) return null;
  return (
    <div className={`${s.riveLayer} ${lista ? s.riveOn : ""}`}>
      <Escena onReady={() => setLista(true)} />
    </div>
  );
}
