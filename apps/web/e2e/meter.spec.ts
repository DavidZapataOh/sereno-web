import type { Page } from "@playwright/test";
import { expect, test } from "./test";

const ENGINE = /\.wasm$/;
const IN_2026 = new Date("2026-12-28T15:00:00Z");
const PENSIONER = "No, tengo pensión de vejez o invalidez";

test.beforeEach(({ page }) => page.clock.setFixedTime(IN_2026));

function fiscalDownloads(page: Page) {
  const urls: string[] = [];
  page.on("request", (request) => {
    if (/fiscal_wasm/.test(request.url())) urls.push(request.url());
  });
  return urls;
}

test("the engine answers what somebody types, and is only downloaded then", async ({
  page,
}) => {
  const downloads = fiscalDownloads(page);
  await page.goto("/medidor", { waitUntil: "networkidle" });
  const result = page.locator("[aria-live=polite]");
  await expect(result).toContainText("$557.300");
  expect(downloads).toEqual([]);

  const income = page.getByLabel("¿Cuánto te pagan al mes?");
  await income.fill("20000000");
  await expect(result).toContainText("Fondo de solidaridad$80.000");
  await expect(result).toContainText("$2.401.800");
  await expect(result).toContainText("te toca declarar");

  await page.getByLabel(PENSIONER).check();
  await expect(result).not.toContainText("Pensión");
  await expect(result).toContainText("$1.041.800");

  await income.fill("1000000");
  await expect(result).toContainText(
    "la ley no te obliga a pagar salud ni pensión",
  );
  await income.fill("");
  await expect(result).toContainText("Escribe cuánto te pagan");
  expect(downloads).toHaveLength(1);
});

test("the income typed on the home page reaches the full meter, and nobody else", async ({
  page,
}) => {
  const sent: string[] = [];
  page.on("request", (request) =>
    sent.push(request.url() + (request.postData() ?? "")),
  );
  await page.goto("/", { waitUntil: "networkidle" });
  await page.getByLabel("¿Cuánto te pagan al mes?").fill("7654321");
  await page.getByRole("link", { name: "Ver mi planilla completa" }).click();
  await expect(page).toHaveURL(/\/medidor$/);
  await expect(page.getByLabel("¿Cuánto te pagan al mes?")).toHaveValue(
    "7.654.321",
  );
  await expect(page.locator("[aria-live=polite]")).toContainText("$3.061.729");
  expect(sent.filter((s) => /7\.?654\.?321/.test(s))).toEqual([]);
});

test("what was answered before the page was ready counts", async ({ page }) => {
  let release = () => {};
  const held = new Promise<void>((resolve) => (release = resolve));
  await page.route(/_next\/static\/.*\.js/, async (route) => {
    await held;
    await route.continue();
  });
  await page.goto("/medidor", { waitUntil: "commit" });
  await page.getByLabel("¿Cuánto te pagan al mes?").fill("20000000");
  await page.getByLabel(PENSIONER).check();
  release();
  await expect(page.locator("[aria-live=polite]")).toContainText("$1.041.800");
});

test("going back keeps the figure of the answer that is shown", async ({
  page,
}) => {
  await page.goto("/medidor", { waitUntil: "networkidle" });
  await page.getByLabel(PENSIONER).check();
  const result = page.locator("[aria-live=polite]");
  await expect(result).toContainText("$250.100");
  await page.goto("/datos");
  await page.goBack({ waitUntil: "networkidle" });
  const picked = await page.getByLabel(PENSIONER).isChecked();
  await expect(result).toContainText(picked ? "$250.100" : "$557.300");
});

test("the year changes by itself", async ({ page }) => {
  const result = page.locator("[aria-live=polite]");
  await page.clock.setFixedTime(new Date("2027-01-01T04:59:00Z"));
  await page.goto("/medidor");
  await expect(result).toContainText("$557.300");
  await page.clock.setFixedTime(new Date("2027-01-01T05:00:00Z"));
  await page.reload();
  await expect(result).toContainText("$559.600");
  await expect(page.getByText("norma de enero a marzo de 2027")).toBeVisible();
  await page.getByLabel("¿Cuánto te pagan al mes?").fill("20000000");
  await expect(result).toContainText("Salud 13,5%$1.080.000");
  await expect(result).toContainText("pasas el tope de 2026");
  await expect(result).toContainText("Para 2027 será más bajo");
  await expect(result).not.toContainText("te toca declarar");
});

test("a page left open changes too, and keeps what was typed", async ({
  page,
}) => {
  await page.clock.setFixedTime(new Date("2027-01-01T04:59:00Z"));
  await page.goto("/medidor?ingreso=6000000");
  const income = page.getByLabel("¿Cuánto te pagan al mes?");
  await expect(income).toHaveValue("6.000.000");
  await income.fill("4800000");
  const result = page.locator("[aria-live=polite]");
  await expect(result).toContainText("$557.300");
  await page.clock.setFixedTime(new Date("2027-01-01T05:00:00Z"));
  await page.evaluate(() =>
    document.dispatchEvent(new Event("visibilitychange")),
  );
  await expect(result).toContainText("$559.600");
  await expect(income).toHaveValue("4.800.000");
});

test("without the engine it says so, and typing tries again", async ({
  page,
}) => {
  await page.route(ENGINE, (route) => route.abort());
  await page.goto("/medidor", { waitUntil: "networkidle" });
  const income = page.getByLabel("¿Cuánto te pagan al mes?");
  const result = page.locator("[aria-live=polite]");
  await income.fill("7000000");
  await expect(result).toContainText("No pudimos cargar el cálculo");
  await page.unroute(ENGINE);
  await income.fill("20000000");
  await expect(result).toContainText("$2.401.800");
});
