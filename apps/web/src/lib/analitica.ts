"use client";

import type { PostHog } from "posthog-js";

/**
 * Medición de la landing con PostHog, servido por el proxy propio /ingest (next.config.ts).
 * Se carga cuando el navegador queda libre, para no tocar la carga de la página.
 * Nunca se envían el celular ni el ingreso exacto: el ingreso va como rango.
 */
const CLAVE = process.env.NEXT_PUBLIC_POSTHOG_KEY;

let ph: PostHog | null = null;
let cargando: Promise<PostHog | null> | null = null;
const cola: [string, Record<string, unknown> | undefined][] = [];

export function iniciarAnalitica(): Promise<PostHog | null> {
  if (!CLAVE || typeof window === "undefined") return Promise.resolve(null);
  if (cargando) return cargando;
  cargando = import("posthog-js").then(({ default: posthog }) => {
    posthog.init(CLAVE, {
      api_host: "/ingest",
      ui_host:
        process.env.NEXT_PUBLIC_POSTHOG_UI_HOST ?? "https://us.posthog.com",
      defaults: "2026-05-30",
      // Sin cookies: lo mínimo en localStorage para que funcionen las grabaciones y las sesiones.
      persistence: "localStorage",
      person_profiles: "identified_only",
      capture_pageview: "history_change",
      capture_dead_clicks: true,
      session_recording: {
        maskAllInputs: true,
        // Resultados del medidor: cifras que dependen del ingreso de la persona.
        maskTextSelector: "[data-ph-mask]",
      },
    });
    ph = posthog;
    for (const [nombre, props] of cola.splice(0))
      posthog.capture(nombre, props);
    return posthog;
  });
  return cargando;
}

/** Registra un evento; si PostHog aún no carga, queda en cola. */
export function evento(nombre: string, props?: Record<string, unknown>) {
  if (!CLAVE) return;
  if (ph) ph.capture(nombre, props);
  else cola.push([nombre, props]);
}

export function idAnonimo(): string | undefined {
  return ph?.get_distinct_id();
}

/** Rango del ingreso mensual, para analizar sin guardar la cifra exacta. */
export function rangoIngreso(pesos: number): string {
  if (pesos < 2_000_000) return "<2M";
  if (pesos < 5_000_000) return "2-5M";
  if (pesos < 10_000_000) return "5-10M";
  if (pesos < 20_000_000) return "10-20M";
  return "20M+";
}

export type PrimerToque = {
  utm_source?: string;
  utm_medium?: string;
  utm_campaign?: string;
  referrer?: string;
  pagina?: string;
};

const LLAVE_TOQUE = "sereno_primer_toque";

/** Guarda en la pestaña de dónde llegó la persona la primera vez (UTM, referente y página de entrada). */
export function guardarPrimerToque() {
  try {
    if (sessionStorage.getItem(LLAVE_TOQUE)) return;
    const q = new URLSearchParams(location.search);
    const toque: PrimerToque = {
      utm_source: q.get("utm_source") ?? undefined,
      utm_medium: q.get("utm_medium") ?? undefined,
      utm_campaign: q.get("utm_campaign") ?? undefined,
      referrer: document.referrer
        ? new URL(document.referrer).hostname
        : undefined,
      pagina: location.pathname,
    };
    sessionStorage.setItem(LLAVE_TOQUE, JSON.stringify(toque));
  } catch {}
}

export function primerToque(): PrimerToque {
  try {
    return JSON.parse(sessionStorage.getItem(LLAVE_TOQUE) ?? "{}");
  } catch {
    return {};
  }
}
