"use client";

import dynamic from "next/dynamic";
import { useEffect, useState } from "react";
import { afterLoadIdle } from "@/lib/after-load";
import { isCapableDevice } from "@/lib/device-capability";
import s from "./Hero.module.css";

const HeroScene = dynamic(() => import("./HeroScene"), { ssr: false });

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
    let fallback = 0;
    // The runtime and its WASM stay out of the first load.
    const cancel = afterLoadIdle(() => {
      setMount(true);
      // If Rive is not ready in time once it starts loading, the HTML cards come back.
      fallback = window.setTimeout(
        () => root.classList.remove("rive-pending"),
        3500,
      );
    }, 600);
    return () => {
      cancel();
      clearTimeout(fallback);
    };
  }, []);

  useEffect(() => {
    if (ready) document.documentElement.classList.add("rive-ready");
  }, [ready]);

  if (!mount) return null;
  return (
    <div className={`${s.riveLayer} ${ready ? s.riveOn : ""}`}>
      <HeroScene className={s.riveCanvas} onReady={() => setReady(true)} />
    </div>
  );
}
