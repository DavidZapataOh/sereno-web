"use strict";

/**
 * Authorizes the shared LHCI browser on a protected Vercel deployment.
 * The secret is sent only to the deployment's origin, once, and Vercel answers
 * with a bypass cookie, so it never reaches Lighthouse settings or reports.
 * https://vercel.com/docs/deployment-protection/methods-to-bypass-deployment-protection/protection-bypass-automation
 *
 * @param {import('puppeteer-core').Browser} browser
 * @param {{url: string}} context
 */
module.exports = async (browser, { url }) => {
  const secret = process.env.VERCEL_AUTOMATION_BYPASS_SECRET;
  if (!secret) return;

  const { origin } = new URL(url);
  const page = await browser.newPage();
  try {
    await page.setRequestInterception(true);
    page.on("request", (request) => {
      // Explicit on every request: Chromium may carry an override across a
      // redirect hop, so other origins get the bypass headers removed.
      const headers = { ...request.headers() };
      delete headers["x-vercel-protection-bypass"];
      delete headers["x-vercel-set-bypass-cookie"];
      if (
        request.isNavigationRequest() &&
        new URL(request.url()).origin === origin
      ) {
        headers["x-vercel-protection-bypass"] = secret;
        headers["x-vercel-set-bypass-cookie"] = "true";
      }
      // The page can close while a request is pending; Puppeteer then rejects.
      request.continue({ headers }).catch(() => {});
    });
    const response = await page.goto(url, { waitUntil: "domcontentloaded" });
    if (!response || !response.ok())
      throw new Error(
        `Protection bypass failed for ${url}: HTTP ${response ? response.status() : "no response"}`,
      );
  } finally {
    await page.close();
  }
};
