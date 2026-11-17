"use client";

import { useEffect, useRef, useState } from "react";
import {
  useRive,
  Layout,
  Fit,
  Alignment,
  RuntimeLoader,
} from "@rive-app/react-canvas";
import { isCapableDevice } from "@/lib/device-capability";
import s from "./Hero.module.css";

RuntimeLoader.setWasmUrl("/rive/rive.wasm");

function Scene({ onReady }: { onReady: () => void }) {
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

  return <RiveComponent className={s.riveCanvas} aria-hidden="true" />;
}

/** Animated logo: the two moons join into the S. The SVG stays underneath as the fallback and for screen readers. */
export function LogoRive() {
  const [mount, setMount] = useState(false);
  const [ready, setReady] = useState(false);

  useEffect(() => {
    const id = requestAnimationFrame(() => setMount(isCapableDevice()));
    return () => cancelAnimationFrame(id);
  }, []);

  useEffect(() => {
    if (ready) document.documentElement.classList.add("logo-ready");
  }, [ready]);

  if (!mount) return null;
  return (
    <span className={`${s.logoRive} ${ready ? s.riveOn : ""}`}>
      <Scene onReady={() => setReady(true)} />
    </span>
  );
}
