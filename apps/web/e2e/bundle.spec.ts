import { expect, test, type Browser } from "@playwright/test";

const baselineURL = process.env.BASELINE_URL ?? "https://sereno.finance";
const targetURL = process.env.BASE_URL ?? "http://localhost:3000";
const bypass = process.env.VERCEL_AUTOMATION_BYPASS_SECRET;

async function homeScriptBytes(browser: Browser, url: string): Promise<number> {
  const context = await browser.newContext({
    extraHTTPHeaders: bypass
      ? { "x-vercel-protection-bypass": bypass }
      : undefined,
  });
  const page = await context.newPage();
  const bodies: Promise<number>[] = [];
  page.on("response", (response) => {
    if (
      /\/_next\/static\/(?:immutable\/)?chunks\/.+\.js$/.test(
        new URL(response.url()).pathname,
      )
    ) {
      bodies.push(response.body().then((body) => body.length));
    }
  });
  await page.goto(url, { waitUntil: "networkidle" });
  // Analytics loads ~1.5s after load, past the first network-idle window; without this the
  // total flips between runs depending on whether that chunk landed in time.
  await page.waitForTimeout(4000);
  await page.waitForLoadState("networkidle");
  const sizes = await Promise.all(bodies);
  await context.close();
  return sizes.reduce((sum, size) => sum + size, 0);
}

test("home first-party JS does not grow", async ({ browser }, testInfo) => {
  test.skip(testInfo.project.name !== "static-1440");
  const baseline = await homeScriptBytes(browser, baselineURL);
  const target = await homeScriptBytes(browser, targetURL);
  test
    .info()
    .annotations.push(
      { type: "baseline-js-bytes", description: String(baseline) },
      { type: "target-js-bytes", description: String(target) },
    );
  expect(target).toBeLessThanOrEqual(baseline);
});
