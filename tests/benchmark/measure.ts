import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import AxeBuilder from "@axe-core/playwright";
import type { Page, Request, Response } from "@playwright/test";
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

export async function measurePage(
  page: Page,
  url: string,
  opts: { route: string; profile: ProfileName; heroSelector?: string },
): Promise<PageMetrics> {
  await applyProfile(page, opts.profile);
  await page.addInitScript({ content: WEB_VITALS_SCRIPT });
  await page.addInitScript(() => {
    const vitals: Vitals = { lcp: null, cls: null, inp: null, longTasks: [] };
    window.__vitals = vitals;
    const options = { reportAllChanges: true };
    const { onLCP, onCLS, onINP } = (
      window as unknown as {
        webVitals: typeof import("web-vitals");
      }
    ).webVitals;
    onLCP((m) => (vitals.lcp = m.value), options);
    onCLS((m) => (vitals.cls = m.value), options);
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

  try {
    await assertDocumentOk(await page.goto(url, { waitUntil: "load" }));
    if (opts.heroSelector)
      await page
        .locator(opts.heroSelector)
        .first()
        .waitFor({ state: "visible" });
    await page.waitForLoadState("networkidle");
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

  const tbt = vitals.longTasks
    .filter((t) => fcp !== null && t.startTime >= fcp)
    .reduce((sum, t) => sum + (t.duration - LONG_TASK_MS), 0);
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
    tbt: Math.round(tbt),
    jsBytes,
    firstPartyJsBytes,
    totalBytes,
    thirdPartyHosts: [...thirdPartyHosts].sort(),
    longTasks: vitals.longTasks.length,
    heroLongTasks,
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

const CHALLENGE_PATTERNS = [
  /just a moment/,
  /checking your browser/,
  /attention required/,
  /verify(ing)? you are (a )?human/,
  /verificaci[oó]n de seguridad/,
  /verificando (que eres|tu navegador)/,
  /access denied/,
  /captcha/,
];

export function detectChallenge(title: string, bodyText: string): boolean {
  const text = `${title}\n${bodyText}`.toLowerCase();
  return CHALLENGE_PATTERNS.some((p) => p.test(text));
}
