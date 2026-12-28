"use client";

import { useEffect, useRef } from "react";
import {
  useRive,
  Layout,
  Fit,
  Alignment,
  RuntimeLoader,
} from "@rive-app/react-canvas";
import { applyBindings, type ChatBindings } from "@/lib/rive-bindings";

RuntimeLoader.setWasmUrl("/rive/rive.wasm");

const QUESTION: keyof ChatBindings["numbers"] = "question";

export default function ChatScene({
  bindings,
  className,
  active,
  visible,
  onReady,
}: {
  bindings: ChatBindings;
  className: string;
  active: number;
  visible: boolean;
  onReady: () => void;
}) {
  const { rive, RiveComponent } = useRive({
    src: "/rive/sereno.riv",
    artboard: "Chat",
    stateMachine: "Chat",
    autoplay: false,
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
    if (!rive || !vmi || started.current) return;
    started.current = true;
    applyBindings(vmi, bindings);
    // Two frames so the scene has drawn before it replaces the poster.
    const raf = requestAnimationFrame(() =>
      requestAnimationFrame(() => notify.current()),
    );
    return () => cancelAnimationFrame(raf);
  }, [rive, bindings]);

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

  return <RiveComponent className={className} aria-hidden="true" />;
}
