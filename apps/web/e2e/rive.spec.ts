import type { Locator } from "@playwright/test";
import { expect, test } from "./test";
import { matchBaselineImages } from "./support";

const START = new Date("2026-11-20T15:00:00Z");

/** Whether each canvas in `scope` has been sized by Rive, which happens once its scene has loaded. */
function canvasesSized(scope: Locator) {
  return scope.evaluateAll((canvases) =>
    canvases.map((c) => {
      const canvas = c as HTMLCanvasElement;
      return canvas.width !== 300 || canvas.height !== 150;
    }),
  );
}

async function snap(canvas: Locator, name: string) {
  await expect(canvas).toHaveScreenshot(name, {
    threshold: 0,
    maxDiffPixels: 0,
  });
}

test("rive canvases match production", async ({ page }) => {
  // Every frame is rendered while the paused clock is advanced, which is slow in headless Chromium.
  test.setTimeout(240_000);
  // The canvases are transparent, so the hero photo behind them is part of each shot.
  const imageProblems = await matchBaselineImages(page);
  // The scenes only load on capable devices (src/lib/device-capability.ts), which CI's runners are not.
  await page.addInitScript(() => {
    for (const property of ["hardwareConcurrency", "deviceMemory"])
      Object.defineProperty(navigator, property, { value: 8 });
  });
  await page.clock.install({ time: START });
  await page.clock.pauseAt(START);
  // The fake performance.now() keeps a few real milliseconds from install, which shifts the
  // frame grid run to run; frames and their timestamps follow the paused Date instead.
  await page.addInitScript((start) => {
    const now = () => Date.now() - start;
    Object.defineProperty(performance, "now", {
      value: now,
      configurable: true,
    });
    window.requestAnimationFrame = (cb) =>
      window.setTimeout(() => cb(now()), 16 - (now() % 16));
    window.cancelAnimationFrame = (id) => window.clearTimeout(id);
  }, START.getTime());
  // The .riv and WASM are held until the scenes have mounted, then load while the clock is
  // paused (Rive sizes each canvas once loaded), so every scene starts on the same tick.
  let release = () => {};
  const mounted = new Promise<void>((resolve) => (release = resolve));
  await page.route(/\/rive\/(sereno\.riv|rive\.wasm)$/, async (route) => {
    await mounted;
    await route.continue();
  });
  await page.goto("/");
  await page.clock.runFor(1000);
  // The scenes' code arrives in real time and React reveals them on a timer: step the clock until
  // their canvases mount. The conversation scene only loads once it is about a screen away; it is
  // checked below.
  const canvases = page.locator("canvas");
  await expect
    .poll(
      async () => {
        await page.clock.runFor(16);
        return canvases.count();
      },
      { intervals: [50], timeout: 30_000 },
    )
    .toBe(3);
  release();
  await expect.poll(() => canvasesSized(canvases)).toEqual([true, true, true]);

  await expect
    .poll(
      async () => {
        await page.clock.runFor(500);
        return page.evaluate(() =>
          ["rive-ready", "logo-ready"].every((c) =>
            document.documentElement.classList.contains(c),
          ),
        );
      },
      { timeout: 30_000 },
    )
    .toBe(true);
  await page.clock.runFor(6000);
  await snap(page.locator("header canvas:not(nav canvas)"), "hero.png");
  await snap(page.locator("nav canvas"), "logo.png");

  const split = page.locator(
    'figure[aria-label="Ejemplo de cómo se reparte un pago"]',
  );
  await split.scrollIntoViewIfNeeded();
  // Scroll and intersection events arrive in real time: let them land before time moves.
  await page.waitForTimeout(500);
  await page.clock.runFor(2000);
  await snap(split.locator("canvas"), "split.png");

  const conversation = page.locator('section[aria-labelledby="contesta"]');
  await conversation.scrollIntoViewIfNeeded();
  // React reveals the lazily loaded scene on a timer: step the clock until its canvas mounts,
  // then let it load with the clock paused, as the other scenes did.
  const phone = conversation.locator("canvas");
  await expect
    .poll(
      async () => {
        await page.clock.runFor(16);
        return phone.count();
      },
      { intervals: [50], timeout: 30_000 },
    )
    .toBe(1);
  await expect.poll(() => canvasesSized(phone)).toEqual([true]);
  await page.waitForTimeout(500);
  await page.clock.runFor(2000);
  await snap(phone, "phone.png");
  await expect(conversation.locator(".sr-only")).toContainText("$557.300");
  expect(
    imageProblems,
    "optimized images could not be matched to the baseline",
  ).toEqual([]);
});
