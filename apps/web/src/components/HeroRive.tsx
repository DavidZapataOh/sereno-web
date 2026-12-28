"use client";

import dynamic from "next/dynamic";
import { useEffect, useState } from "react";
import { afterLoadIdle } from "@/lib/after-load";
import { RIVE_MAX_WAIT, isCapableDevice } from "@/lib/device-capability";
import type { HeroBindings } from "@/lib/rive-bindings";
import s from "./Hero.module.css";

const FALLBACK_MS = 3500;

const HeroScene = dynamic(() => import("./HeroScene"), { ssr: false });

/** Mounts the Rive scene over the HTML cards and replaces them once it is ready. */
export function HeroRive({ bindings }: { bindings: HeroBindings }) {
  const [mount, setMount] = useState(false);
  const [ready, setReady] = useState(false);

  useEffect(() => {
    const root = document.documentElement;
    if (!isCapableDevice()) {
      root.classList.remove("rive-pending");
      return;
    }
    // The runtime and its WASM wait for the page to load, but never longer than RIVE_MAX_WAIT.
    const cancel = afterLoadIdle(() => setMount(true), {
      timeout: 600,
      maxWait: RIVE_MAX_WAIT,
    });
    // If Rive is not ready in time, the HTML cards come back. Since loading starts within
    // RIVE_MAX_WAIT, Rive always gets at least FALLBACK_MS - RIVE_MAX_WAIT once it has started.
    const fallback = setTimeout(
      () => root.classList.remove("rive-pending"),
      FALLBACK_MS,
    );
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
      <HeroScene
        bindings={bindings}
        className={s.riveCanvas}
        onReady={() => setReady(true)}
      />
    </div>
  );
}
