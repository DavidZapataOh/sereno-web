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
import { isCapableDevice } from "@/lib/device-capability";
import s from "./Hero.module.css";

RuntimeLoader.setWasmUrl("/rive/rive.wasm");

const { contribution: p, threshold } = SAMPLE;

/** Values the scene shows: computed from the tax rules, never typed into the .riv. */
const VIEW_MODEL: Record<string, string> = {
  ["planilla"]: formatCop(p.total),
  ["desglose"]: `Salud ${formatCop(p.health)} · Pensión ${formatCop(p.pension)} · ARL ${formatCop(p.arl)}`,
  ["avanceTexto"]: formatPercent(threshold.progress),
  ["faltan"]: `Te faltan ${formatCop(threshold.remaining)}`,
  ["fuente"]: `UVT 2026 = ${formatCop(UVT_2026)}`,
};

function Scene({ onReady }: { onReady: () => void }) {
  const { rive, RiveComponent } = useRive({
    src: "/rive/sereno.riv",
    artboard: "Hero",
    stateMachine: "Hero",
    // Paused so the entrance starts once the main thread is free and does not drop frames.
    autoplay: false,
    autoBind: true,
    layout: new Layout({ fit: Fit.Contain, alignment: Alignment.TopLeft }),
  });
  const started = useRef(false);
  const notify = useRef(onReady);
  useEffect(() => {
    notify.current = onReady;
  }, [onReady]);

  useEffect(() => {
    const vmi = rive?.viewModelInstance;
    if (!rive || !vmi || started.current) return;
    started.current = true;
    for (const [k, v] of Object.entries(VIEW_MODEL)) {
      const prop = vmi.string(k);
      if (prop) prop.value = v;
    }
    const progress = vmi.number("avance");
    if (progress) progress.value = threshold.progress;
    let t = 0;
    const raf = requestAnimationFrame(() =>
      requestAnimationFrame(() => {
        notify.current();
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

/** Mounts the Rive scene over the HTML cards and replaces them once it is ready. */
export function HeroRive() {
  const [mount, setMount] = useState(false);
  const [ready, setReady] = useState(false);

  useEffect(() => {
    const root = document.documentElement;
    if (!isCapableDevice()) {
      root.classList.remove("rive-pending");
      return;
    }
    // If Rive is not ready in time, the HTML cards come back.
    const fallback = setTimeout(
      () => root.classList.remove("rive-pending"),
      3500,
    );
    const w = window as Window & {
      requestIdleCallback?: (cb: () => void, o?: { timeout: number }) => number;
    };
    const go = () => setMount(true);
    if (w.requestIdleCallback) w.requestIdleCallback(go, { timeout: 600 });
    else setTimeout(go, 200);
    return () => clearTimeout(fallback);
  }, []);

  useEffect(() => {
    if (ready) document.documentElement.classList.add("rive-ready");
  }, [ready]);

  if (!mount) return null;
  return (
    <div className={`${s.riveLayer} ${ready ? s.riveOn : ""}`}>
      <Scene onReady={() => setReady(true)} />
    </div>
  );
}
