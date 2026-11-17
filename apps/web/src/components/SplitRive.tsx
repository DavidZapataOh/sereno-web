"use client";

import dynamic from "next/dynamic";
import { useEffect, useRef, useState } from "react";
import { splitBindings } from "@/lib/rive-bindings";
import { afterLoadIdle } from "@/lib/after-load";
import { isCapableDevice } from "@/lib/device-capability";
import poster1x from "../../assets/rive/split-poster-1x.webp";
import poster2x from "../../assets/rive/split-poster-2x.webp";
import { Split } from "./Split";
import s from "./Sections.module.css";

const SplitScene = dynamic(() => import("./SplitScene"), { ssr: false });

const { strings } = splitBindings;

/**
 * The payment split: Rive driven by scroll on capable devices, HTML elsewhere. Until the scene
 * has drawn, its first frame stands in as a poster.
 */
export function SplitRive() {
  const [rich, setRich] = useState(false);
  const [mount, setMount] = useState(false);
  const [ready, setReady] = useState(false);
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
        {!ready && (
          // Lossless first frame of the scene: the image optimizer would re-encode it.
          // eslint-disable-next-line @next/next/no-img-element
          <img
            className={s.splitPoster}
            src={poster1x.src}
            srcSet={`${poster1x.src} 1x, ${poster2x.src} 2x`}
            width={poster1x.width}
            height={poster1x.height}
            alt=""
            loading="lazy"
            decoding="async"
          />
        )}
        {mount && (
          <SplitScene
            className={`${s.splitCanvas} ${ready ? "" : s.splitPending}`}
            host={host}
            onReady={() => setReady(true)}
          />
        )}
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
