import { readFile } from "node:fs/promises";
import { expect, test } from "@playwright/test";
import { checkBudgets } from "../budgets";
import { startFixtureServer } from "../fixtures/server";
import {
  assertDocumentOk,
  auditA11y,
  detectChallenge,
  DocumentError,
  measurePage,
} from "../measure";

let origin: string;
let close: () => Promise<void>;

test.beforeAll(async () => {
  ({ origin, close } = await startFixtureServer());
});

test.afterAll(async () => {
  await close();
});

const mobile = { route: "/", profile: "mobile" } as const;

test("light fixture is within budgets", async ({ page }) => {
  const metrics = await measurePage(page, `${origin}/light.html`, mobile);
  expect(checkBudgets(metrics)).toEqual([]);
  expect(metrics.lcp).toBeGreaterThan(0);
  expect(metrics.networkIdle).toBe(true);
});

test("page whose network never idles is still measured", async ({ page }) => {
  const metrics = await measurePage(page, `${origin}/busy.html`, {
    ...mobile,
    networkIdleTimeoutMs: 2000,
  });
  expect(metrics.networkIdle).toBe(false);
  expect(metrics.lcp).toBeGreaterThan(0);
});

test("heavy fixture breaks the script budget", async ({ page }) => {
  const metrics = await measurePage(page, `${origin}/heavy.html`, mobile);
  expect(metrics.jsBytes).toBeGreaterThanOrEqual(102400);
  expect(checkBudgets(metrics).map((v) => v.metric)).toContain("jsBytes");
});

test("layout shift fixture reports cls above 0.05", async ({ page }) => {
  const metrics = await measurePage(page, `${origin}/shift.html`, mobile);
  expect(metrics.cls).toBeGreaterThan(0.05);
});

test("shift caused by a click is not counted", async ({ page }) => {
  const measuring = measurePage(page, `${origin}/click-shift.html`, mobile);
  await page.locator("#expand").click();
  const metrics = await measuring;
  expect(metrics.cls).not.toBeNull();
  expect(metrics.cls).toBeLessThanOrEqual(0.05);
});

test("page without contentful paint reports no tbt", async ({ page }) => {
  const metrics = await measurePage(page, `${origin}/blank.html`, mobile);
  expect(metrics.tbt).toBeNull();
  expect(checkBudgets(metrics).map((v) => v.metric)).not.toContain("tbt");
});

test("profile that does not match the context is rejected", async ({
  page,
}) => {
  await expect(
    measurePage(page, `${origin}/light.html`, {
      route: "/",
      profile: "tablet",
    }),
  ).rejects.toThrow(/tablet/);
});

test("hero long task is counted", async ({ page }) => {
  const metrics = await measurePage(page, `${origin}/heavy.html`, mobile);
  expect(metrics.heroLongTasks).toBeGreaterThanOrEqual(1);
});

test("third-party hosts by registrable domain", async ({ page }) => {
  const fixture = (name: string) =>
    readFile(new URL(`../fixtures/${name}`, import.meta.url));
  const bodies: Record<
    string,
    { body: () => Promise<Buffer | string>; contentType: string }
  > = {
    "https://www.light.test/third-party.html": {
      body: () => fixture("third-party.html"),
      contentType: "text/html; charset=utf-8",
    },
    "https://cdn.other-a.com/x.js": {
      body: async () => "window.a = 1;",
      contentType: "text/javascript",
    },
    "https://static.other-b.net/y.js": {
      body: async () => "window.b = 2;",
      contentType: "text/javascript",
    },
    "https://img.light.test/z.png": {
      body: async () =>
        Buffer.from(
          "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=",
          "base64",
        ),
      contentType: "image/png",
    },
  };
  await page.route("https://**/*", async (route) => {
    const entry = bodies[route.request().url()];
    if (!entry) return route.abort();
    await route.fulfill({
      body: await entry.body(),
      contentType: entry.contentType,
    });
  });

  const metrics = await measurePage(
    page,
    "https://www.light.test/third-party.html",
    mobile,
  );
  expect(metrics.thirdPartyHosts).toEqual([
    "cdn.other-a.com",
    "static.other-b.net",
  ]);
});

test("axe flags a missing label as serious", async ({ page }) => {
  await page.goto(`${origin}/a11y-broken.html`);
  const broken = await auditA11y(page);
  const label = broken.violations.find((v) => v.id === "label");
  expect(label?.impact).toMatch(/^(critical|serious)$/);

  await page.goto(`${origin}/light.html`);
  expect((await auditA11y(page)).violations).toEqual([]);
});

test("401 is a document error", async ({ page }) => {
  await expect(
    assertDocumentOk(await page.goto(`${origin}/401`)),
  ).rejects.toThrow(DocumentError);
});

test("challenge page is detected", async ({ page }) => {
  expect(detectChallenge("Just a moment...", "")).toBe(true);
  expect(detectChallenge("", "Verificación de seguridad")).toBe(true);
  expect(
    detectChallenge("", "Verificacio\u0301n de seguridad".normalize("NFD")),
  ).toBe(true);
  expect(detectChallenge("Access denied", "")).toBe(true);
  expect(
    detectChallenge(
      "Declara tu renta",
      "This site is protected by reCAPTCHA and the Google Privacy Policy and Terms of Service apply.",
    ),
  ).toBe(false);

  await page.goto(`${origin}/challenge.html`);
  expect(
    detectChallenge(await page.title(), await page.locator("body").innerText()),
  ).toBe(true);

  await page.goto(`${origin}/light.html`);
  expect(
    detectChallenge(await page.title(), await page.locator("body").innerText()),
  ).toBe(false);
});
