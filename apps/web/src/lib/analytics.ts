"use client";

import type { CaptureResult, PostHog } from "posthog-js";

/**
 * Landing analytics with PostHog, served through our own /ingest proxy (next.config.ts).
 * Loaded when the browser is idle so page load is untouched.
 * The phone number and the exact income are never sent: income goes as a band.
 */
const KEY = process.env.NEXT_PUBLIC_POSTHOG_KEY;

/**
 * Keeps PostHog from deriving a location from the visitor's IP address, which the privacy notice does
 * not name (https://posthog.com/docs/privacy/data-collection#location-data-when-ips-are-discarded).
 */
export function withoutLocation(event: CaptureResult | null) {
  if (event) event.properties.$geoip_disable = true;
  return event;
}

let ph: PostHog | null = null;
let loading: Promise<PostHog | null> | null = null;
const queue: [string, Record<string, unknown> | undefined][] = [];

export function initAnalytics(): Promise<PostHog | null> {
  if (!KEY || typeof window === "undefined") return Promise.resolve(null);
  if (loading) return loading;
  loading = import("posthog-js").then(({ default: posthog }) => {
    posthog.init(KEY, {
      api_host: "/ingest",
      ui_host:
        process.env.NEXT_PUBLIC_POSTHOG_UI_HOST ?? "https://us.posthog.com",
      defaults: "2026-05-30",
      // No cookies: only the minimum in localStorage so recordings and sessions work.
      persistence: "localStorage",
      before_send: withoutLocation,
      person_profiles: "identified_only",
      capture_pageview: "history_change",
      capture_dead_clicks: true,
      // Nothing reads heatmaps or surveys; skipping them keeps their scripts off the page.
      capture_heatmaps: false,
      disable_surveys: true,
      // Recording starts from startRecording(), after the page has loaded.
      disable_session_recording: true,
      session_recording: {
        maskAllInputs: true,
        // Meter results: figures that depend on the person's income.
        maskTextSelector: "[data-ph-mask]",
      },
    });
    ph = posthog;
    for (const [name, props] of queue.splice(0)) posthog.capture(name, props);
    return posthog;
  });
  return loading;
}

/** Starts session recording, honoring the project's replay settings. */
export async function startRecording() {
  (await initAnalytics())?.startSessionRecording();
}

/** Captures an event; queued until PostHog has loaded. */
export function track(event: string, properties?: Record<string, unknown>) {
  if (!KEY) return;
  if (ph) ph.capture(event, properties);
  else queue.push([event, properties]);
}

export function anonymousId(): string | undefined {
  return ph?.get_distinct_id();
}

/** Monthly income band, so analysis never needs the exact figure. */
export function incomeBand(
  monthlyIncome: number,
): "<2M" | "2-5M" | "5-10M" | "10-20M" | "20M+" {
  if (monthlyIncome < 2_000_000) return "<2M";
  if (monthlyIncome < 5_000_000) return "2-5M";
  if (monthlyIncome < 10_000_000) return "5-10M";
  if (monthlyIncome < 20_000_000) return "10-20M";
  return "20M+";
}

export type FirstTouch = {
  utm_source?: string;
  utm_medium?: string;
  utm_campaign?: string;
  referrer?: string;
  landing_page?: string;
};

const FIRST_TOUCH_KEY = "sereno_first_touch";

/** Remembers in this tab where the person first arrived from (UTM, referrer, landing page). */
export function saveFirstTouch() {
  try {
    if (sessionStorage.getItem(FIRST_TOUCH_KEY)) return;
    const q = new URLSearchParams(location.search);
    const touch: FirstTouch = {
      utm_source: q.get("utm_source") ?? undefined,
      utm_medium: q.get("utm_medium") ?? undefined,
      utm_campaign: q.get("utm_campaign") ?? undefined,
      referrer: document.referrer
        ? new URL(document.referrer).hostname
        : undefined,
      landing_page: location.pathname,
    };
    sessionStorage.setItem(FIRST_TOUCH_KEY, JSON.stringify(touch));
  } catch {}
}

export function firstTouch(): FirstTouch {
  try {
    return JSON.parse(sessionStorage.getItem(FIRST_TOUCH_KEY) ?? "{}");
  } catch {
    return {};
  }
}
