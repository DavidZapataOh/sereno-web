import { createHash } from "node:crypto";
import { expect, test } from "./test";

test("the files of the rules are the ones whose hash is shown", async ({
  page,
}) => {
  await page.goto("/normas");
  const files = page.locator("li", { has: page.locator("code") });
  await expect(files).toHaveCount(2);
  for (const file of await files.all()) {
    const href = await file.getByRole("link").getAttribute("href");
    const body = await (await page.request.get(href!)).body();
    await expect(file.locator("code")).toHaveText(
      createHash("sha256").update(body).digest("hex"),
    );
  }
});

test("each figure is in its year, with what is still pending", async ({
  page,
}) => {
  await page.goto("/normas");
  const rule = (name: string) =>
    page.getByRole("article").filter({
      has: page.getByRole("heading", { name, exact: true }),
    });
  await expect(rule("Salario mínimo mensual")).toContainText(
    /2026\$1\.750\.905Decreto 1469 de 2025.*2027\$1\.927\.746Decreto 1985 de 2026/,
  );
  await expect(rule("Ingresos brutos")).toContainText(
    /20261\.400 UVT\$73\.324\.000.*2027Aún no cargamos las reglas de 2027/,
  );
  await expect(rule("UVT")).toContainText("La DIAN no ha fijado la de 2027");
  await expect(
    page.getByRole("columnheader", { name: /^Desde/ }),
  ).toContainText(["Desde enero de 2026", "Desde mayo de 2026"]);
  await expect(page.getByText("El archivo pesa")).toHaveCount(1);
});
