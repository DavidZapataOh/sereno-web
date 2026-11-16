import { expect, test } from "@playwright/test";

const phone = process.env.WAITLIST_TEST_PHONE;

// Writes a real row and a real analytics event, so it only runs against a deployment on purpose.
test.skip(!phone, "WAITLIST_TEST_PHONE is not set");

test("home waitlist stores the phone", async ({ page }) => {
  await page.goto("/#avisame");
  const form = page.locator("#avisame form");
  await form.getByRole("textbox").fill(phone!);
  await form.getByRole("checkbox").check();
  await form.getByRole("button", { name: "Avisarme" }).click();
  await expect(page.locator("#avisame").getByRole("status")).toHaveText(
    "Listo. Te escribimos por WhatsApp cuando abramos, una sola vez.",
  );
});

test("legacy endpoint rejects an invalid phone", async ({ request }) => {
  const response = await request.post("/api/avisame", {
    data: { numero: "1", acepta: true },
  });
  expect(response.status()).toBe(422);
});
