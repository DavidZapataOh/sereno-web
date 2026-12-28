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
