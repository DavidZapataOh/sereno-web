import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import AxeBuilder from "@axe-core/playwright";
import {
  errors,
  type Page,
  type Request,
  type Response,
} from "@playwright/test";
import { getDomain } from "tldts";
import { PROFILES, type ProfileName } from "./profiles";
import type { PageMetrics } from "./types";

// The IIFE build is not in the package exports map, so it is resolved next to the main entry.
// Playwright scopes init scripts, so the IIFE's `var webVitals` must be published on window.
const WEB_VITALS_SCRIPT = `${readFileSync(
  join(
    dirname(createRequire(import.meta.url).resolve("web-vitals")),
    "web-vitals.iife.js",
  ),
  "utf8",
)}\nwindow.webVitals = webVitals;`;
const SETTLE_MS = 3000;
// Pages that poll or stream never reach networkidle; past this they are measured as they stand.
const NETWORK_IDLE_TIMEOUT_MS = 15_000;
const LONG_TASK_MS = 50;

export class DocumentError extends Error {
  constructor(
    readonly url: string,
    readonly status: number | null,
  ) {
    super(
      status === null
        ? `No document response for ${url}`
        : `Document ${url} answered ${status}`,
    );
    this.name = "DocumentError";
  }
}

export type A11yResult = {
  violations: {
    id: string;
    impact: "minor" | "moderate" | "serious" | "critical";
    nodes: number;
  }[];
};

type Vitals = {
  lcp: number | null;
  cls: number | null;
  inp: number | null;
  longTasks: { startTime: number; duration: number }[];
};

declare global {
  interface Window {
    __vitals: Vitals;
  }
}

export async function applyProfile(
  page: Page,
  profile: ProfileName,
): Promise<void> {
  const { cpuSlowdown, network } = PROFILES[profile];
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("Emulation.setCPUThrottlingRate", { rate: cpuSlowdown });
  if (network) {
    await cdp.send("Network.enable");
    await cdp.send("Network.emulateNetworkConditions", {
      offline: false,
      latency: network.latencyMs,
      downloadThroughput: (network.downloadKbps * 1024) / 8,
      uploadThroughput: (network.uploadKbps * 1024) / 8,
    });
  }
}

function registrableDomain(hostname: string): string {
  return getDomain(hostname) ?? hostname;
}

async function assertContextMatches(
  page: Page,
  profile: ProfileName,
): Promise<void> {
  const { viewport, deviceScaleFactor } = PROFILES[profile];
  const actualViewport = page.viewportSize();
  const actualScale = await page.evaluate(() => window.devicePixelRatio);
  if (
    actualViewport?.width !== viewport.width ||
    actualViewport.height !== viewport.height ||
    actualScale !== deviceScaleFactor
  )
    throw new Error(
      `Page context does not match the ${profile} profile: expected ${viewport.width}x${viewport.height} @${deviceScaleFactor}x, got ${actualViewport ? `${actualViewport.width}x${actualViewport.height}` : "no viewport"} @${actualScale}x. Create the context with contextOptions("${profile}").`,
    );
}

export async function measurePage(
  page: Page,
  url: string,
  opts: {
    route: string;
    profile: ProfileName;
    heroSelector?: string;
    networkIdleTimeoutMs?: number;
  },
): Promise<PageMetrics> {
  await assertContextMatches(page, opts.profile);
  await applyProfile(page, opts.profile);
  await page.addInitScript({ content: WEB_VITALS_SCRIPT });
  await page.addInitScript(() => {
    const vitals: Vitals = { lcp: null, cls: null, inp: null, longTasks: [] };
    window.__vitals = vitals;
    const options = { reportAllChanges: true };
    const { onLCP, onINP } = (
      window as unknown as {
        webVitals: typeof import("web-vitals");
      }
    ).webVitals;
    onLCP((m) => (vitals.lcp = m.value), options);
    // Chromium marks shifts after the emulated mobile viewport change as input (crbug.com/1094974), so input is tracked here instead of hadRecentInput.
    const inputs: number[] = [];
    const recordInput = (event: Event) => {
      if (event.isTrusted) inputs.push(event.timeStamp);
    };
    for (const type of ["pointerdown", "keydown"])
      addEventListener(type, recordInput, { capture: true, passive: true });
    // Layout Instability: a shift within 500 ms of input is expected; the rest use web-vitals session windows.
    let session = { value: 0, first: 0, last: 0 };
    new PerformanceObserver((list) => {
      for (const entry of list.getEntries() as (PerformanceEntry & {
        value: number;
      })[]) {
        const t = entry.startTime;
        if (inputs.some((input) => t >= input && t - input < 500)) continue;
        if (
          session.value > 0 &&
          t - session.last < 1000 &&
          t - session.first < 5000
        ) {
          session.value += entry.value;
          session.last = t;
        } else session = { value: entry.value, first: t, last: t };
        vitals.cls = Math.max(vitals.cls ?? 0, session.value);
      }
    }).observe({ type: "layout-shift", buffered: true });
    addEventListener("load", () => (vitals.cls ??= 0), { once: true });
    onINP((m) => (vitals.inp = m.value), options);
    new PerformanceObserver((list) => {
      for (const { startTime, duration } of list.getEntries())
        vitals.longTasks.push({ startTime, duration });
    }).observe({ type: "longtask", buffered: true });
  });

  const sizes: Promise<{ request: Request; bytes: number }>[] = [];
  const onFinished = (request: Request) =>
    sizes.push(
      request.sizes().then((s) => ({
        request,
        bytes: s.responseBodySize + s.responseHeadersSize,
      })),
    );
  page.on("requestfinished", onFinished);

  let networkIdle = true;
  try {
    await assertDocumentOk(await page.goto(url, { waitUntil: "load" }));
    if (opts.heroSelector)
      await page
        .locator(opts.heroSelector)
        .first()
        .waitFor({ state: "visible" });
    networkIdle = await page
      .waitForLoadState("networkidle", {
        timeout: opts.networkIdleTimeoutMs ?? NETWORK_IDLE_TIMEOUT_MS,
      })
      .then(
        () => true,
        (error: unknown) => {
          if (error instanceof errors.TimeoutError) return false;
          throw error;
        },
      );
    await page.waitForTimeout(SETTLE_MS);
    await page.evaluate(() => {
      Object.defineProperty(document, "visibilityState", {
        configurable: true,
        get: () => "hidden",
      });
      document.dispatchEvent(new Event("visibilitychange"));
    });
  } finally {
    page.off("requestfinished", onFinished);
  }

  const { vitals, fcp } = await page.evaluate(() => ({
    vitals: window.__vitals,
    fcp:
      performance.getEntriesByName("first-contentful-paint")[0]?.startTime ??
      null,
  }));

  const site = registrableDomain(new URL(page.url()).hostname);
  const thirdPartyHosts = new Set<string>();
  let jsBytes = 0;
  let firstPartyJsBytes = 0;
  let totalBytes = 0;
  for (const { request, bytes } of await Promise.all(sizes)) {
    const { hostname, protocol } = new URL(request.url());
    if (protocol !== "http:" && protocol !== "https:") continue;
    const firstParty = registrableDomain(hostname) === site;
    if (!firstParty) thirdPartyHosts.add(hostname);
    totalBytes += bytes;
    if (request.resourceType() === "script") {
      jsBytes += bytes;
      if (firstParty) firstPartyJsBytes += bytes;
    }
  }

  // Lighthouse TBT: only the part of each task after FCP counts, minus the 50 ms allowance.
  const tbt =
    fcp === null
      ? null
      : vitals.longTasks.reduce((sum, t) => {
          const blocking =
            t.startTime +
            t.duration -
            Math.max(t.startTime, fcp) -
            LONG_TASK_MS;
          return blocking > 0 ? sum + blocking : sum;
        }, 0);
  const heroLongTasks = vitals.longTasks.filter(
    (t) => vitals.lcp === null || t.startTime < vitals.lcp,
  ).length;

  return {
    url,
    route: opts.route,
    profile: opts.profile,
    lcp: vitals.lcp,
    cls: vitals.cls,
    inp: vitals.inp,
    tbt: tbt === null ? null : Math.round(tbt),
    jsBytes,
    firstPartyJsBytes,
    totalBytes,
    thirdPartyHosts: [...thirdPartyHosts].sort(),
    longTasks: vitals.longTasks.length,
    heroLongTasks,
    networkIdle,
  };
}

export async function auditA11y(page: Page): Promise<A11yResult> {
  const { violations } = await new AxeBuilder({ page })
    .withTags(["wcag2a", "wcag2aa", "wcag21aa", "wcag22aa"])
    .analyze();
  return {
    violations: violations.map((v) => ({
      id: v.id,
      impact: v.impact ?? "minor",
      nodes: v.nodes.length,
    })),
  };
}

export async function assertDocumentOk(
  response: Response | null,
): Promise<void> {
  if (!response) throw new DocumentError("unknown", null);
  const status = response.status();
  if (status < 200 || status >= 300)
    throw new DocumentError(response.url(), status);
}

// Phrases only interstitials use; checked against the title and the body.
const CHALLENGE_PHRASES = [
  /just a moment/,
  /checking your browser/,
  /verify(ing)? you are (a )?human/,
  /verificacion de seguridad/,
  /verificando (que eres|tu navegador)/,
];
// Words that also appear in ordinary pages (e.g. reCAPTCHA notices), so only the title counts.
const CHALLENGE_TITLES = [/captcha/, /access denied/, /attention required/];

function normalize(text: string): string {
  return text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
}

export function detectChallenge(title: string, bodyText: string): boolean {
  const head = normalize(title);
  const text = `${head}\n${normalize(bodyText)}`;
  return (
    CHALLENGE_PHRASES.some((p) => p.test(text)) ||
    CHALLENGE_TITLES.some((p) => p.test(head))
  );
}
