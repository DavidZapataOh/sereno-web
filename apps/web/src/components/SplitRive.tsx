"use client";

import dynamic from "next/dynamic";
import { useEffect, useRef, useState } from "react";
import { splitBindings } from "@/lib/rive-bindings";
import { afterLoadIdle } from "@/lib/after-load";
import { isCapableDevice } from "@/lib/device-capability";
import { Split } from "./Split";
import s from "./Sections.module.css";

const SplitScene = dynamic(() => import("./SplitScene"), { ssr: false });

const { strings } = splitBindings;

/** The payment split: Rive driven by scroll on capable devices, HTML elsewhere. */
export function SplitRive() {
  const [rich, setRich] = useState(false);
  const [mount, setMount] = useState(false);
  const host = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const id = requestAnimationFrame(() =>
      setRich(isCapableDevice({ allowMobile: false })),
    );
    return () => cancelAnimationFrame(id);
  }, []);

  // The runtime and its WASM stay out of the first load.
  useEffect(() => {
    if (rich) return afterLoadIdle(() => setMount(true));
  }, [rich]);

  if (!rich) return <Split />;
  return (
    <figure
      className={s.splitRive}
      aria-label="Ejemplo de cómo se reparte un pago"
    >
      <div ref={host} className={s.splitStage}>
        {mount && <SplitScene className={s.splitCanvas} host={host} />}
      </div>
      <p className="sr-only">
        {`Te pagaron ${strings.total}: tuya ${strings.yours}, planilla ${strings.contribution}, para la DIAN ${strings.tax} y meta ${strings.goal}.`}
      </p>
      <figcaption className={s.splitCaption}>
        La planilla sale de la norma 2026. Lo de la DIAN y la meta lo decides
        tú; Sereno nunca mueve tu plata.
      </figcaption>
    </figure>
  );
}
