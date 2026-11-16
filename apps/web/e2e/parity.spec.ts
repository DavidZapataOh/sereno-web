import { expect, test } from "@playwright/test";
import { matchBaselineImages, ROUTES, settle, slug } from "./support";

for (const route of ROUTES) {
  test(`parity ${route}`, async ({ page }) => {
    const imageProblems = await matchBaselineImages(page);
    await page.clock.install({ time: new Date("2026-11-20T15:00:00Z") });
    await page.goto(route);
    await settle(page);
    expect(
      imageProblems,
      "optimized images could not be matched to the baseline",
    ).toEqual([]);
    await expect(page).toHaveScreenshot(`${slug(route)}.png`, {
      fullPage: true,
      threshold: 0,
      maxDiffPixels: 0,
      animations: "disabled",
      caret: "hide",
      mask: [page.locator("canvas")],
    });
  });
}
