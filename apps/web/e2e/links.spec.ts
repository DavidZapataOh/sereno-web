import { expect, test } from "@playwright/test";

test("public links keep working", async ({ page }) => {
  await page.goto("/medidor?ingreso=6000000");
  await expect(page.locator("#ingreso")).toHaveValue("6.000.000");
  await page.goto("/");
  for (const id of [
    "avisame",
    "precio",
    "como-funciona",
    "preguntas",
    "medidor",
    "perfiles",
  ])
    await expect(page.locator(`#${id}`)).toHaveCount(1);
  await page.goto("/#avisame");
  await expect(page.locator("#avisame form")).toBeVisible();
});
