"use client";

import { useEffect } from "react";
import { usePathname } from "next/navigation";
import { evento, guardarPrimerToque, iniciarAnalitica } from "@/lib/analitica";

/**
 * Arranca la medición cuando el navegador queda libre y registra qué secciones se ven
 * (al menos un 20% en pantalla durante un segundo), como hace Heru con section_view.
 */
export function Analitica() {
  const ruta = usePathname();

  useEffect(() => {
    guardarPrimerToque();
    const w = window as Window & {
      requestIdleCallback?: (cb: () => void, o?: { timeout: number }) => number;
    };
    if (w.requestIdleCallback)
      w.requestIdleCallback(() => void iniciarAnalitica(), { timeout: 4000 });
    else setTimeout(() => void iniciarAnalitica(), 2500);
  }, []);

  useEffect(() => {
    const vistas = new Set<string>();
    const timers = new Map<Element, number>();
    const io = new IntersectionObserver(
      (entradas) => {
        for (const e of entradas) {
          const id = e.target.getAttribute("aria-labelledby") ?? e.target.id;
          if (!id || vistas.has(id)) continue;
          if (e.isIntersecting) {
            timers.set(
              e.target,
              window.setTimeout(() => {
                vistas.add(id);
                evento("section_viewed", { section: id, path: ruta });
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
  }, [ruta]);

  return null;
}
