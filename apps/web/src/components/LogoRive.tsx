"use client";

import dynamic from "next/dynamic";
import { useEffect, useState } from "react";
import { afterLoadIdle } from "@/lib/after-load";
import { RIVE_MAX_WAIT, isCapableDevice } from "@/lib/device-capability";
import s from "./Hero.module.css";

const LogoScene = dynamic(() => import("./LogoScene"), { ssr: false });

/** Animated logo: the two moons join into the S. The SVG stays underneath as the fallback and for screen readers. */
export function LogoRive() {
  const [mount, setMount] = useState(false);
  const [ready, setReady] = useState(false);

  useEffect(() => {
    if (!isCapableDevice()) return;
    return afterLoadIdle(() => setMount(true), {
      timeout: 600,
      maxWait: RIVE_MAX_WAIT,
    });
  }, []);

  useEffect(() => {
    if (ready) document.documentElement.classList.add("logo-ready");
  }, [ready]);

  if (!mount) return null;
  return (
    <span className={`${s.logoRive} ${ready ? s.riveOn : ""}`}>
      <LogoScene className={s.riveCanvas} onReady={() => setReady(true)} />
    </span>
  );
}
