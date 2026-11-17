import { rename } from "node:fs/promises";
import { join, relative } from "node:path";
import type { Browser, BrowserContext, Locator, Page } from "@playwright/test";
import {
  applyProfile,
  assertDocumentOk,
  auditA11y,
  DocumentError,
  detectChallenge,
  measurePage,
} from "../measure";
import { contextOptions, PROFILES, type ProfileName } from "../profiles";
import { type FlowResult, flowDir } from "../run-store";
import type { FlowSpec, Step, Target } from "../targets";

const CONSENT_TIMEOUT_MS = 5_000;
const BLOCKING_STATUSES = new Set([403, 429]);

function locate(page: Page, step: Step): Locator {
  if (step.selector) return page.locator(step.selector).first();
  if (!step.role)
    throw new Error(`Step needs a role or a selector: ${JSON.stringify(step)}`);
  return page
    .getByRole(step.role as Parameters<Page["getByRole"]>[0], {
      name: step.name,
    })
    .first();
}

async function runStep(
  page: Page,
  step: Step,
  timeout?: number,
): Promise<void> {
  const target = locate(page, step);
  switch (step.action) {
    case "click":
      return target.click({ timeout });
    case "fill":
      return target.fill(step.value ?? "", { timeout });
    case "select":
      await target.selectOption(step.value ?? "", { timeout });
      return;
    case "wait":
      return target.waitFor({ state: "visible", timeout });
  }
}

async function acceptConsent(page: Page, consent: Step): Promise<boolean> {
  try {
    await runStep(page, consent, CONSENT_TIMEOUT_MS);
    return true;
  } catch {
    return false;
  }
}

async function isChallenge(page: Page): Promise<boolean> {
  return detectChallenge(
    await page.title(),
    await page.locator("body").innerText(),
  );
}

/**
 * Vercel's Protection Bypass for Automation, sent once to the origin with redirects not followed, so
 * the secret never reaches another host. The cookie it sets reaches the measured context through the
 * storage state.
 * https://vercel.com/docs/deployment-protection/methods-to-bypass-deployment-protection/protection-bypass-automation
 */
async function authorize(
  context: BrowserContext,
  origin: string,
  secret: string,
): Promise<void> {
  try {
    const response = await context.request.get(new URL("/", origin).href, {
      headers: {
        "x-vercel-protection-bypass": secret,
        "x-vercel-set-bypass-cookie": "true",
      },
      maxRedirects: 0,
    });
    await response.dispose();
  } catch {
    // Playwright's call log lists every request header, the secret included, so its message is dropped.
    throw new Error(`Protection bypass request to ${origin} failed`);
  }
}

/** Removes the bypass secret and Vercel's bypass cookie from a message that leaves the flow. */
function redact(message: string, secret?: string): string {
  const scrubbed = message.replace(
    /_vercel_jwt=[^;\s]*/g,
    "_vercel_jwt=[redacted]",
  );
  return secret ? scrubbed.replaceAll(secret, "[redacted]") : scrubbed;
}

/**
 * Runs one flow. The check load (status, challenge, consent) happens in its own context; only its
 * storage state reaches the measured context, so the measured load is a cold first visit.
 * With `videoDir`, the measured context is recorded to `<videoDir>/flow.webm`. With `bypassSecret`,
 * the target's origin is authorized first.
 */
export async function runFlow(
  browser: Browser,
  opts: {
    target: Target;
    flow: FlowSpec;
    profile: ProfileName;
    runDir: string;
    videoDir?: string;
    bypassSecret?: string;
  },
): Promise<FlowResult> {
  const { target, flow, profile, runDir, videoDir, bypassSecret } = opts;
  const result: FlowResult = {
    targetId: target.id,
    flow: flow.id,
    profile,
    status: "ok",
    method: "playwright",
    screenshots: [],
    consentAccepted: false,
  };
  let measured: BrowserContext | undefined;
  try {
    const url = new URL(flow.path, target.origin).href;

    const check = await browser.newContext(contextOptions(profile));
    let storageState: Awaited<ReturnType<BrowserContext["storageState"]>>;
    try {
      if (bypassSecret) await authorize(check, target.origin, bypassSecret);
      const page = await check.newPage();
      await applyProfile(page, profile);
      await assertDocumentOk(await page.goto(url, { waitUntil: "load" }));
      if (await isChallenge(page)) return { ...result, status: "blocked" };
      if (flow.consent)
        result.consentAccepted = await acceptConsent(page, flow.consent);
      storageState = await check.storageState();
    } finally {
      await check.close();
    }

    measured = await browser.newContext({
      ...contextOptions(profile),
      storageState,
      serviceWorkers: "block",
      recordVideo: videoDir
        ? { dir: videoDir, size: PROFILES[profile].viewport }
        : undefined,
    });
    const pages: Page[] = [];
    measured.on("page", (p) => pages.push(p));
    const page = await measured.newPage();
    const metrics = await measurePage(page, url, {
      route: flow.path,
      profile,
      heroSelector: flow.heroSelector,
    });
    if (await isChallenge(page)) return { ...result, status: "blocked" };
    result.metrics = metrics;

    if (flow.steps?.length) {
      const start = performance.now();
      for (const step of flow.steps) await runStep(page, step);
      result.flowMs = Math.round(performance.now() - start);
    }

    result.a11y = await auditA11y(page);

    await page.emulateMedia({ reducedMotion: "reduce" });
    const screenshot = join(flowDir(runDir, result), "full.png");
    await page.screenshot({
      path: screenshot,
      fullPage: true,
      animations: "disabled",
      scale: "css",
      mask: flow.mask?.map((selector) => page.locator(selector)),
    });
    result.screenshots.push(relative(runDir, screenshot));

    await measured.close();
    measured = undefined;
    const video = page.video();
    if (videoDir && video) {
      // axe opens a blank page of its own; only the flow's recording is kept.
      for (const other of pages)
        if (other !== page) await other.video()?.delete();
      const path = join(videoDir, "flow.webm");
      await rename(await video.path(), path);
      result.video = relative(runDir, path);
    }
    return result;
  } catch (error) {
    const blocked =
      error instanceof DocumentError &&
      error.status !== null &&
      BLOCKING_STATUSES.has(error.status);
    return {
      ...result,
      status: blocked ? "blocked" : "error",
      metrics: undefined,
      error: redact(
        error instanceof Error ? error.message : String(error),
        bypassSecret,
      ),
    };
  } finally {
    await measured?.close();
  }
}
