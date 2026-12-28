import type { Page } from "@playwright/test";
import { expect, test } from "./test";

const ENGINE = /\.wasm$/;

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
  const result = page.locator("[data-ph-mask]");
  await expect(result).toContainText("$557.300");
  expect(downloads).toEqual([]);

  const income = page.getByLabel("¿Cuánto te pagan al mes?");
  await income.fill("20000000");
  await expect(result).toContainText("Fondo de solidaridad$80.000");
  await expect(result).toContainText("$2.401.800");
  await expect(result).toContainText("te toca declarar");

  await page.getByLabel("No, ya tengo mi pensión").check();
  await expect(result).not.toContainText("Pensión");
  await expect(result).toContainText("$1.041.800");

  await income.fill("1000000");
  await expect(result).toContainText("la ley no te obliga a cotizar");
  await income.fill("");
  await expect(result).toContainText("Escribe cuánto te pagan");
  expect(downloads).toHaveLength(1);
});

test("the income of the address is worked out on the server", async ({
  page,
}) => {
  await page.route(ENGINE, (route) => route.abort());
  await page.goto("/medidor?ingreso=20000000");
  await expect(page.locator("[data-ph-mask]")).toContainText("$2.401.800");
});

test("without the engine it says so, and typing tries again", async ({
  page,
}) => {
  await page.route(ENGINE, (route) => route.abort());
  await page.goto("/medidor", { waitUntil: "networkidle" });
  const income = page.getByLabel("¿Cuánto te pagan al mes?");
  const result = page.locator("[data-ph-mask]");
  await income.fill("7000000");
  await expect(result).toContainText("No pudimos cargar el cálculo");
  await page.unroute(ENGINE);
  await income.fill("20000000");
  await expect(result).toContainText("$2.401.800");
});
