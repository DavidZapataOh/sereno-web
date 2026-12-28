"use client";

import { useEffect, useRef } from "react";
import {
  useRive,
  Layout,
  Fit,
  Alignment,
  RuntimeLoader,
} from "@rive-app/react-canvas";
import { applyBindings, type SplitBindings } from "@/lib/rive-bindings";

RuntimeLoader.setWasmUrl("/rive/rive.wasm");

const PROGRESS: keyof SplitBindings["numbers"] = "progress";

/** 0-1: starts once the whole card is in view and ends when its top edge reaches 20% of the viewport. */
function progressOf(el: HTMLElement) {
  const r = el.getBoundingClientRect();
  const vh = window.innerHeight;
  return Math.min(1, Math.max(0, (vh * 0.62 - r.top) / (vh * 0.42)));
}

export default function SplitScene({
  bindings,
  className,
  host,
  onReady,
}: {
  bindings: SplitBindings;
  className: string;
  host: React.RefObject<HTMLDivElement | null>;
  onReady: () => void;
}) {
  const { rive, RiveComponent } = useRive({
    src: "/rive/sereno.riv",
    artboard: "Split",
    stateMachine: "Split",
    autoplay: true,
    autoBind: true,
    layout: new Layout({ fit: Fit.Contain, alignment: Alignment.Center }),
  });
  const started = useRef(false);
  const notify = useRef(onReady);
  useEffect(() => {
    notify.current = onReady;
  }, [onReady]);

  useEffect(() => {
    const vmi = rive?.viewModelInstance;
    const el = host.current;
    if (!rive || !vmi || !el || started.current) return;
    started.current = true;
    applyBindings(vmi, bindings);
    // Two frames so the scene has drawn before it replaces the poster.
    const ready = requestAnimationFrame(() =>
      requestAnimationFrame(() => notify.current()),
    );
    const prog = vmi.number(PROGRESS);
    if (!prog) return () => cancelAnimationFrame(ready);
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
      cancelAnimationFrame(ready);
    };
  }, [rive, host, bindings]);

  return <RiveComponent className={className} aria-hidden="true" />;
}
