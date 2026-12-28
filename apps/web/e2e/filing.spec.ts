import { gunzipSync } from "node:zlib";
import type { Page, Request } from "@playwright/test";
import { expect, test } from "./test";

const EARNED = "¿Cuánto ganaste en todo 2026?";
const TRANSFERS = "¿Cuánto pasaste entre tus propias cuentas?";
const REST = [
  "¿Cuánto te prestaron?",
  "¿Qué otra plata entró?",
  "¿Cuánto gastaste con tarjeta de crédito?",
  "¿Y sin tarjeta de crédito?",
  "¿Cuánto vale todo lo tuyo al 31 de diciembre de 2026?",
];
/** All that a request carries, also when PostHog compresses it. */
function carried(request: Request) {
  const body = request.postDataBuffer();
  const packed = body?.[0] === 0x1f && body[1] === 0x8b;
  return `${request.url()} ${body ? (packed ? gunzipSync(body) : body).toString() : ""}`;
}
const answer = (page: Page) => page.locator("#resultado");

test("it says no only once everything is answered, and then why yes", async ({
  page,
}) => {
  const engine: string[] = [];
  page.on("request", (request) => {
    if (/fiscal_wasm/.test(request.url())) engine.push(request.url());
  });
  await page.goto("/debo-declarar", { waitUntil: "networkidle" });
  expect(engine).toEqual([]);

  await page.getByLabel(EARNED).fill("47654321");
  await expect(answer(page)).toContainText("Aún falta para saberlo");
  await page.getByLabel(TRANSFERS).fill("0");
  for (const label of REST) await page.getByLabel(label).fill("0");
  await expect(answer(page)).toContainText("No te toca declarar");

  await page.getByLabel(TRANSFERS).fill("30000000");
  await expect(answer(page)).toContainText("Te toca declarar");
  await expect(answer(page)).toContainText("tope de consignaciones");
  await expect(answer(page)).toContainText("Entró a tus cuentas$77.654.321");
  await expect(answer(page)).toContainText("Ganaste$47.654.321");
  await expect(answer(page)).toContainText("$30.000.000 entraron además de");

  await page.getByLabel(/régimen simple/).check();
  await expect(answer(page)).toContainText("No presentas esta declaración");
});

test("the figure is grouped without moving where somebody is typing", async ({
  page,
}) => {
  await page.goto("/debo-declarar", { waitUntil: "networkidle" });
  const earned = page.getByLabel(EARNED);
  await earned.fill("123456");
  await earned.press("Home");
  await earned.press("ArrowRight");
  await earned.pressSequentially("99");
  await expect(earned).toHaveValue("19.923.456");

  await earned.fill("1234");
  await earned.press("End");
  for (let i = 0; i < 3; i++) await earned.press("ArrowLeft");
  await earned.press("Backspace");
  await expect(earned).toHaveValue("234");
});

test("cents of a pasted figure are not pesos", async ({ page, context }) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  await page.goto("/debo-declarar", { waitUntil: "networkidle" });
  const earned = page.getByLabel(EARNED);
  for (const [copied, expected] of [
    ["$ 47.654.321,00", "47.654.321"],
    ["47654321.5", "47.654.321"],
    ["47.654.321", "47.654.321"],
  ]) {
    await page.evaluate((text) => navigator.clipboard.writeText(text), copied);
    await earned.fill("");
    await earned.press("ControlOrMeta+v");
    await expect(earned).toHaveValue(expected);
  }
});

test("what was answered before the page was ready counts", async ({ page }) => {
  let release = () => {};
  const held = new Promise<void>((resolve) => (release = resolve));
  await page.route(/_next\/static\/.*\.js/, async (route) => {
    await held;
    await route.continue();
  });
  await page.goto("/debo-declarar", { waitUntil: "commit" });
  await page.getByLabel(EARNED).fill("80000000");
  release();
  await expect(answer(page)).toContainText("Te toca declarar");
});

test("without the engine it says so, and typing tries again", async ({
  page,
}) => {
  await page.route(/\.wasm$/, (route) => route.abort());
  await page.goto("/debo-declarar", { waitUntil: "networkidle" });
  await page.getByLabel(EARNED).fill("8000000");
  await expect(answer(page)).toContainText("No pudimos cargar el cálculo");
  await page.unroute(/\.wasm$/);
  await page.getByLabel(EARNED).fill("80000000");
  await expect(answer(page)).toContainText("Te toca declarar");
});

test("the answer at the bottom never hides the field in use", async ({
  page,
}) => {
  await page.goto("/debo-declarar", { waitUntil: "networkidle" });
  await page.getByLabel(EARNED).fill("80000000");
  const bar = page.getByRole("link", { name: /Ver por qué/ });
  await expect(bar).toBeVisible();
  for (const label of [TRANSFERS, ...REST]) {
    const field = page.getByLabel(label);
    while (!(await field.evaluate((el) => el === document.activeElement)))
      await page.keyboard.press("Tab");
    await expect
      .poll(async () => {
        const [a, b] = [await field.boundingBox(), await bar.boundingBox()];
        return a!.y + a!.height <= b!.y;
      })
      .toBe(true);
  }
});

test.describe("as somebody whom analytics counts", () => {
  // PostHog sends nothing from a browser that says it is automated.
  test.use({
    userAgent:
      "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/153.0.0.0 Mobile Safari/537.36",
  });

  test("neither the figures nor the answer leave the page", async ({
    page,
  }) => {
    await page.addInitScript(() =>
      Object.defineProperty(navigator, "webdriver", { get: () => false }),
    );
    const sent: string[] = [];
    page.on("request", (request) => sent.push(carried(request)));
    // Kept from PostHog, as these visits are not real, and with its capture of clicks on.
    await page.route(/\/ingest\/(?!static)/, (route) =>
      /config\.js/.test(route.request().url())
        ? route.fulfill({ status: 404 })
        : route.fulfill({
            json: {
              autocapture_opt_out: false,
              supportedCompression: ["gzip-js"],
              featureFlags: {},
            },
          }),
    );
    await page.goto("/debo-declarar", { waitUntil: "networkidle" });
    await page.getByLabel(EARNED).fill("47654321");
    await page.getByLabel(TRANSFERS).fill("30000000");
    await page.getByRole("link", { name: /Ver por qué/ }).click();
    await page.getByText("¿Lo que entra a Nequi").click();
    const clicks = () => sent.filter((s) => s.includes("$autocapture"));
    // Only builds with an analytics key send events.
    if (sent.some((s) => s.includes("/ingest/")))
      await expect.poll(() => clicks().length, { timeout: 8000 }).toBeTruthy();
    expect(page.url()).toMatch(/\/debo-declarar#resultado$/);
    expect(
      sent.filter((s) => /[47]7\.?654\.?321|Te toca|Ver por qué/.test(s)),
    ).toEqual([]);
  });
});
