"use client";

import { useEffect, useRef } from "react";
import {
  useRive,
  Layout,
  Fit,
  Alignment,
  RuntimeLoader,
} from "@rive-app/react-canvas";

RuntimeLoader.setWasmUrl("/rive/rive.wasm");

export default function LogoScene({
  className,
  onReady,
}: {
  className: string;
  onReady: () => void;
}) {
  const { rive, RiveComponent } = useRive({
    src: "/rive/sereno.riv",
    artboard: "Logo",
    stateMachine: "Logo",
    autoplay: false,
    autoBind: true,
    layout: new Layout({ fit: Fit.Contain, alignment: Alignment.CenterLeft }),
  });
  const started = useRef(false);
  const notify = useRef(onReady);
  useEffect(() => {
    notify.current = onReady;
  }, [onReady]);

  useEffect(() => {
    if (!rive || started.current) return;
    started.current = true;
    let t = 0;
    const raf = requestAnimationFrame(() =>
      requestAnimationFrame(() => {
        notify.current();
        t = window.setTimeout(() => rive.play(), 80);
      }),
    );
    return () => {
      cancelAnimationFrame(raf);
      clearTimeout(t);
    };
  }, [rive]);

  return <RiveComponent className={className} aria-hidden="true" />;
}
