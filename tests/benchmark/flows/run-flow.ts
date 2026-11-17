import { join, relative } from "node:path";
import type { Locator, Page } from "@playwright/test";
import {
  applyProfile,
  assertDocumentOk,
  auditA11y,
  DocumentError,
  detectChallenge,
  measurePage,
} from "../measure";
import type { ProfileName } from "../profiles";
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

/** Runs one flow on a fresh page whose context was created with `contextOptions(profile)`. */
export async function runFlow(
  page: Page,
  opts: {
    target: Target;
    flow: FlowSpec;
    profile: ProfileName;
    runDir: string;
  },
): Promise<FlowResult> {
  const { target, flow, profile, runDir } = opts;
  const result: FlowResult = {
    targetId: target.id,
    flow: flow.id,
    profile,
    status: "ok",
    method: "playwright",
    screenshots: [],
    consentAccepted: false,
  };
  try {
    const url = new URL(flow.path, target.origin).href;
    await applyProfile(page, profile);
    await assertDocumentOk(await page.goto(url, { waitUntil: "load" }));
    if (
      detectChallenge(
        await page.title(),
        await page.locator("body").innerText(),
      )
    )
      return { ...result, status: "blocked" };
    if (flow.consent)
      result.consentAccepted = await acceptConsent(page, flow.consent);

    // The consent cookie stays; the HTTP cache goes so the measured load is a first visit.
    const cdp = await page.context().newCDPSession(page);
    await cdp.send("Network.clearBrowserCache");
    await cdp.detach();
    result.metrics = await measurePage(page, url, {
      route: flow.path,
      profile,
      heroSelector: flow.heroSelector,
    });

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
      error: error instanceof Error ? error.message : String(error),
    };
  }
}
