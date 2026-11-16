"use client";

import { useEffect, useRef, useState } from "react";
import {
  useRive,
  Layout,
  Fit,
  Alignment,
  RuntimeLoader,
} from "@rive-app/react-canvas";
import { equipoCapaz } from "@/lib/capaz";
import s from "./Hero.module.css";

RuntimeLoader.setWasmUrl("/rive/rive.wasm");

function Escena({ onReady }: { onReady: () => void }) {
  const { rive, RiveComponent } = useRive({
    src: "/rive/sereno.riv",
    artboard: "Logo",
    stateMachine: "Logo",
    autoplay: false,
    autoBind: true,
    layout: new Layout({ fit: Fit.Contain, alignment: Alignment.CenterLeft }),
  });
  const iniciado = useRef(false);
  const avisar = useRef(onReady);
  useEffect(() => {
    avisar.current = onReady;
  }, [onReady]);

  useEffect(() => {
    if (!rive || iniciado.current) return;
    iniciado.current = true;
    let t = 0;
    const raf = requestAnimationFrame(() =>
      requestAnimationFrame(() => {
        avisar.current();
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

/** Logo animado: las dos lunas se juntan en la S. El SVG queda debajo como respaldo y para lectores de pantalla. */
export function LogoRive() {
  const [montar, setMontar] = useState(false);
  const [lista, setLista] = useState(false);

  useEffect(() => {
    const id = requestAnimationFrame(() => setMontar(equipoCapaz()));
    return () => cancelAnimationFrame(id);
  }, []);

  useEffect(() => {
    if (lista) document.documentElement.classList.add("logo-ready");
  }, [lista]);

  if (!montar) return null;
  return (
    <span className={`${s.logoRive} ${lista ? s.riveOn : ""}`}>
      <Escena onReady={() => setLista(true)} />
    </span>
  );
}
