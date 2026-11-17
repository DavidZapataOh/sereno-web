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
      if (
        !request.isNavigationRequest() ||
        new URL(request.url()).origin !== origin
      ) {
        request.continue();
        return;
      }
      request.continue({
        headers: {
          ...request.headers(),
          "x-vercel-protection-bypass": secret,
          "x-vercel-set-bypass-cookie": "true",
        },
      });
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
