"use client";

import { useEffect } from "react";
import { usePathname } from "next/navigation";
import {
  track,
  saveFirstTouch,
  initAnalytics,
  startRecording,
} from "@/lib/analytics";
import { afterLoadIdle } from "@/lib/after-load";

/**
 * Starts analytics once the browser is idle and session recording once the page has loaded,
 * and records which sections are seen (at least 20% on screen for one second).
 */
export function AnalyticsLoader() {
  const path = usePathname();

  useEffect(() => {
    saveFirstTouch();
    const w = window as Window & {
      requestIdleCallback?: (cb: () => void, o?: { timeout: number }) => number;
    };
    if (w.requestIdleCallback)
      w.requestIdleCallback(() => void initAnalytics(), { timeout: 4000 });
    else setTimeout(() => void initAnalytics(), 2500);
    return afterLoadIdle(() => void startRecording(), 4000);
  }, []);

  useEffect(() => {
    const seen = new Set<string>();
    const timers = new Map<Element, number>();
    const io = new IntersectionObserver(
      (entries) => {
        for (const e of entries) {
          const id = e.target.getAttribute("aria-labelledby") ?? e.target.id;
          if (!id || seen.has(id)) continue;
          if (e.isIntersecting) {
            timers.set(
              e.target,
              window.setTimeout(() => {
                seen.add(id);
                track("section_viewed", { section: id, path });
              }, 1000),
            );
          } else {
            clearTimeout(timers.get(e.target));
          }
        }
      },
      { threshold: 0.2 },
    );
    document
      .querySelectorAll("main section[aria-labelledby], main section[id]")
      .forEach((el) => io.observe(el));
    return () => {
      io.disconnect();
      timers.forEach((t) => clearTimeout(t));
    };
  }, [path]);

  return null;
}
