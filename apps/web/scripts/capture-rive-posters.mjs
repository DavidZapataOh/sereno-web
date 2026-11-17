// Captures the first frame of the split and chat Rive scenes as lossless WebP posters, composited
// over their flat page background (a straight-alpha export of the premultiplied canvas would be
// off by one in semi-transparent pixels).
// - Split: 1x and 2x at its fixed 1140 px stage, pixel for pixel.
// - Chat: the artboard at 3x (1320 x 2580), resized to 2x and 1x; its box follows the viewport,
//   so the page scales it the way Rive scales the artboard (contain, centred).
// Usage, with the site running (pnpm build && pnpm start): node scripts/capture-rive-posters.mjs
// Needs cwebp (libwebp). Run it again whenever either scene in the .riv changes.
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { chromium } from "@playwright/test";

const BASE = process.env.BASE_URL ?? "http://localhost:3000";
const OUT = new URL("../assets/rive/", import.meta.url);
const work = mkdtempSync(join(tmpdir(), "rive-posters-"));
const browser = await chromium.launch();

for (const scale of [1, 2]) {
  // Tall enough that the split is on screen while its scroll progress is still 0.
  const page = await browser.newPage({
    viewport: { width: 1440, height: 1600 },
    deviceScaleFactor: scale,
  });
  await page.goto(BASE + "/");
  // The Rive canvas, once it has drawn and the poster is gone.
  await page.waitForFunction(() => {
    const canvases = document.querySelectorAll("figure canvas");
    return (
      canvases.length === 1 &&
      canvases[0].width !== 300 &&
      getComputedStyle(canvases[0]).opacity === "1"
    );
  });
  await page.waitForTimeout(1000);
  const canvas = page.locator("figure canvas");
  const { box, frame } = await canvas.evaluate((c) => {
    const r = c.getBoundingClientRect();
    return {
      box: { x: r.x, y: r.y, width: r.width, height: r.height },
      frame: c.toDataURL("image/png"),
    };
  });
  // Where the canvas lands on the device-pixel grid depends on its ancestors' offsets, so a
  // screenshot one device pixel taller and wider on each side is matched against the canvas's
  // own pixels to find it.
  const pad = 1 / scale;
  const clip = {
    x: Math.floor(box.x * scale) / scale - pad,
    y: Math.floor(box.y * scale) / scale - pad,
    width: box.width + 3 * pad,
    height: box.height + 3 * pad,
  };
  const shot = (await page.screenshot({ clip })).toString("base64");
  await page.waitForTimeout(1000);
  if (shot !== (await page.screenshot({ clip })).toString("base64"))
    throw new Error("the split scene is still moving at progress 0");
  const poster = await page.evaluate(
    async ({ frame, shot }) => {
      const pixels = async (url) => {
        const bitmap = await createImageBitmap(
          await (await fetch(url)).blob(),
          { premultiplyAlpha: "none" },
        );
        const c = new OffscreenCanvas(bitmap.width, bitmap.height);
        const ctx = c.getContext("2d");
        ctx.drawImage(bitmap, 0, 0);
        return { c, data: ctx.getImageData(0, 0, c.width, c.height).data };
      };
      const f = await pixels(frame);
      const s = await pixels(shot);
      const [w, h, sw] = [f.c.width, f.c.height, s.c.width];
      let best = { error: Infinity, dx: 0, dy: 0 };
      for (let dy = 0; dy <= 2; dy++)
        for (let dx = 0; dx <= 2; dx++) {
          let error = 0;
          for (let y = 0; y < h; y += 2)
            for (let x = 0; x < w; x += 2) {
              const i = (y * w + x) * 4;
              const j = ((y + dy) * sw + x + dx) * 4;
              // Only opaque canvas pixels: they must match the screenshot exactly.
              if (f.data[i + 3] === 255)
                for (let k = 0; k < 3; k++)
                  error += Math.abs(f.data[i + k] - s.data[j + k]);
            }
          if (error < best.error) best = { error, dx, dy };
        }
      if (best.error !== 0)
        throw new Error(`canvas not found in the screenshot (${best.error})`);
      const out = new OffscreenCanvas(w, h);
      out.getContext("2d").drawImage(s.c, -best.dx, -best.dy);
      const blob = await out.convertToBlob({ type: "image/png" });
      const bytes = new Uint8Array(await blob.arrayBuffer());
      let binary = "";
      for (const b of bytes) binary += String.fromCharCode(b);
      return btoa(binary);
    },
    { frame, shot: `data:image/png;base64,${shot}` },
  );
  const png = join(work, `split-${scale}x.png`);
  writeFileSync(png, Buffer.from(poster, "base64"));
  execFileSync("cwebp", [
    "-quiet",
    "-lossless",
    "-exact",
    "-z",
    "9",
    png,
    "-o",
    new URL(`split-poster-${scale}x.webp`, OUT).pathname,
  ]);
  await page.close();
}

// Chat: 3.3x makes the 400 px wide phone box exactly three times the 440 x 860 artboard. The
// phone sits just below the viewport, close enough to load the scene but not visible, so the
// scene stays paused on its first frame.
{
  const page = await browser.newPage({
    viewport: { width: 1920, height: 1080 },
    // A hair above 3.3 so 400 x 3.3 does not round down to 1319.
    deviceScaleFactor: 3.300001,
  });
  await page.goto(BASE + "/");
  await page.evaluate(() => {
    const wrap = document.querySelector(
      'section[aria-labelledby="contesta"] > div',
    );
    window.scrollTo(
      0,
      wrap.getBoundingClientRect().top + scrollY - innerHeight + 1,
    );
  });
  const canvas = page.locator('section[aria-labelledby="contesta"] canvas');
  await page.waitForFunction(() => {
    const c = document.querySelector(
      'section[aria-labelledby="contesta"] canvas',
    );
    return (
      c && c.width === 1320 && getComputedStyle(c.parentElement).opacity === "1"
    );
  });
  await page.waitForTimeout(1000);
  const png = await canvas.evaluate((c) => {
    const out = document.createElement("canvas");
    out.width = c.width;
    out.height = c.height;
    const ctx = out.getContext("2d");
    ctx.fillStyle = getComputedStyle(document.body).backgroundColor;
    ctx.fillRect(0, 0, out.width, out.height);
    ctx.drawImage(c, 0, 0);
    return out.toDataURL("image/png");
  });
  const file = join(work, "chat-3x.png");
  writeFileSync(file, Buffer.from(png.split(",")[1], "base64"));
  for (const [scale, width] of [
    [3, 0],
    [2, 880],
    [1, 440],
  ]) {
    const resize = width
      ? ["-resize", String(width), String((width * 2580) / 1320)]
      : [];
    execFileSync("cwebp", [
      "-quiet",
      "-lossless",
      "-exact",
      "-z",
      "9",
      ...resize,
      file,
      "-o",
      new URL(`chat-start-${scale}x.webp`, OUT).pathname,
    ]);
  }
  await page.close();
}

await browser.close();
rmSync(work, { recursive: true });
