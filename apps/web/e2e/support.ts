import type { Page, Route } from "@playwright/test";

export const ROUTES = [
  "/",
  "/medidor",
  "/datos",
  "/calendario-tributario-2027",
] as const;

export function slug(route: string): string {
  return route === "/" ? "home" : route.replace(/^\//, "");
}

export async function settle(page: Page): Promise<void> {
  await page.evaluate(async () => {
    const step = window.innerHeight;
    for (let y = 0; y < document.documentElement.scrollHeight; y += step) {
      window.scrollTo(0, y);
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
    window.scrollTo(0, 0);
    await document.fonts.ready;
    await Promise.all(
      Array.from(document.images).map(async (img) => {
        if (!img.complete) {
          await new Promise((resolve) => {
            img.addEventListener("load", resolve, { once: true });
            img.addEventListener("error", resolve, { once: true });
          });
        }
        await img.decode().catch(() => undefined);
      }),
    );
  });
}

const baselineURL = process.env.BASELINE_URL ?? "https://sereno.finance";
const targetURL = process.env.BASE_URL ?? "http://localhost:3000";
const bypassHeaders: Record<string, string> = process.env
  .VERCEL_AUTOMATION_BYPASS_SECRET
  ? {
      "x-vercel-protection-bypass": process.env.VERCEL_AUTOMATION_BYPASS_SECRET,
    }
  : {};

// Same source asset, different encoder: Vercel's image optimizer and the local
// `next start` (sharp) emit different bytes for one webp, which is not a page change.
const IMAGE_ROUTE = /\/_next\/image\?url=([^&"\s,]+)&amp;w=(\d+)&amp;q=(\d+)/g;

function imageKey(encodedUrl: string, width: string, quality: string): string {
  const path = decodeURIComponent(encodedUrl);
  const file = path
    .slice(path.lastIndexOf("/") + 1)
    .replace(/\.[a-z0-9_-]{8,}(\.\w+)$/i, "$1");
  return `${file}|${width}|${quality}`;
}

let baselineImages: Promise<Map<string, string>> | undefined;

function loadBaselineImages(): Promise<Map<string, string>> {
  baselineImages ??= (async () => {
    const images = new Map<string, string>();
    for (const route of ROUTES) {
      const html = await (
        await fetch(new URL(route, baselineURL), { headers: bypassHeaders })
      ).text();
      for (const [, url, width, quality] of html.matchAll(IMAGE_ROUTE)) {
        images.set(
          imageKey(url, width, quality),
          `/_next/image?url=${url}&w=${width}&q=${quality}`,
        );
      }
    }
    return images;
  })();
  return baselineImages;
}

async function sameBytes(a: string, b: string): Promise<boolean> {
  const [left, right] = await Promise.all(
    [a, b].map(async (url) =>
      Buffer.from(
        await (await fetch(url, { headers: bypassHeaders })).arrayBuffer(),
      ),
    ),
  );
  return left.equals(right);
}

/**
 * When the target is not the baseline origin, serves optimized images from the baseline so
 * encoder differences do not show up as pixels, after proving the source asset is byte-identical.
 */
export async function matchBaselineImages(page: Page): Promise<string[]> {
  const problems: string[] = [];
  if (new URL(baselineURL).origin === new URL(targetURL).origin)
    return problems;
  const images = await loadBaselineImages();
  const verified = new Map<string, Promise<boolean>>();

  await page.route("**/_next/image?**", async (route: Route) => {
    const request = new URL(route.request().url());
    const source = request.searchParams.get("url") ?? "";
    const width = request.searchParams.get("w") ?? "";
    const quality = request.searchParams.get("q") ?? "";
    const baselinePath = images.get(
      imageKey(encodeURIComponent(source), width, quality),
    );
    if (!baselinePath) {
      problems.push(
        `no baseline image for ${imageKey(encodeURIComponent(source), width, quality)} (requested ${request.pathname}${request.search} from ${page.url()})`,
      );
      return route.abort();
    }

    const baselineSource = decodeURIComponent(
      new URL(baselinePath, baselineURL).searchParams.get("url") ?? "",
    );
    const check =
      verified.get(source) ??
      sameBytes(
        new URL(source, targetURL).href,
        new URL(baselineSource, baselineURL).href,
      );
    verified.set(source, check);
    if (!(await check)) {
      problems.push(
        `source asset ${source} differs between target and baseline`,
      );
      return route.abort();
    }

    return route.fulfill({
      response: await route.fetch({
        url: new URL(baselinePath, baselineURL).href,
      }),
    });
  });
  return problems;
}
