import type { CaptureResult } from "posthog-js";
import { afterEach, expect, test, vi } from "vitest";
import { incomeBand, withoutLocation } from "./analytics";
import { captureServerEvent } from "./server-analytics";

afterEach(() => {
  vi.unstubAllEnvs();
  vi.unstubAllGlobals();
});

test("incomeBand", () => {
  expect(
    [1_999_999, 2_000_000, 5_000_000, 10_000_000, 20_000_000].map(incomeBand),
  ).toEqual(["<2M", "2-5M", "5-10M", "10-20M", "20M+"]);
});

test("browser events ask PostHog for no location", () => {
  const event: CaptureResult = {
    uuid: "0",
    event: "$pageview",
    properties: { utm_source: "instagram" },
  };
  expect(withoutLocation(event)?.properties).toEqual({
    utm_source: "instagram",
    $geoip_disable: true,
  });
  expect(withoutLocation(null)).toBeNull();
});

test("server events ask PostHog for no location", async () => {
  vi.stubEnv("NEXT_PUBLIC_POSTHOG_KEY", "phc_test");
  const fetch = vi.fn<typeof globalThis.fetch>(async () => new Response());
  vi.stubGlobal("fetch", fetch);
  await captureServerEvent("waitlist_joined", "someone", {});
  const body = JSON.parse(String(fetch.mock.calls[0]?.[1]?.body));
  expect(body.properties.$geoip_disable).toBe(true);
});
