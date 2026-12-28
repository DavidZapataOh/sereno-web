"use client";

import { useEffect, useRef } from "react";
import {
  useRive,
  Layout,
  Fit,
  Alignment,
  RuntimeLoader,
} from "@rive-app/react-canvas";
import { applyBindings, type HeroBindings } from "@/lib/rive-bindings";

RuntimeLoader.setWasmUrl("/rive/rive.wasm");

export default function HeroScene({
  bindings,
  className,
  onReady,
}: {
  bindings: HeroBindings;
  className: string;
  onReady: () => void;
}) {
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
    applyBindings(vmi, bindings);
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
  }, [rive, bindings]);

  return <RiveComponent className={className} aria-hidden="true" />;
}
