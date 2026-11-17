import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { fetchCrux } from "./crux";

const fixture = (name: string) =>
  readFileSync(
    new URL(`./fixtures/crux/${name}.json`, import.meta.url),
    "utf8",
  );

const reply = (status: number, body: string) =>
  (async () =>
    new Response(body, {
      status,
      headers: { "content-type": "application/json" },
    })) as unknown as typeof fetch;

describe("fetchCrux", () => {
  it("parses p75 from a real record", async () => {
    const record = JSON.parse(fixture("record-ok"));
    const result = await fetchCrux("https://www.monarch.com", {
      apiKey: "k",
      fetch: reply(200, fixture("record-ok")),
    });
    expect(result.status).toBe("ok");
    if (result.status !== "ok") return;
    expect(result.p75.lcp).toBe(
      record.record.metrics.largest_contentful_paint.percentiles.p75,
    );
    expect(result.p75.cls).toBe(
      Number(record.record.metrics.cumulative_layout_shift.percentiles.p75),
    );
    expect(typeof result.p75.cls).toBe("number");
    expect(result.collectionPeriod.first).toMatch(/^\d{4}-\d{2}-\d{2}$/);
    expect(result.collectionPeriod.last).toMatch(/^\d{4}-\d{2}-\d{2}$/);
  });

  it("404 means no field data", async () => {
    const result = await fetchCrux("https://sereno.finance", {
      apiKey: "k",
      fetch: reply(404, fixture("record-not-found")),
    });
    expect(result).toEqual({
      origin: "https://sereno.finance",
      status: "no-data",
    });
  });

  it("other errors throw", async () => {
    await expect(
      fetchCrux("https://x.test", { apiKey: "k", fetch: reply(403, "{}") }),
    ).rejects.toThrow(/403/);
  });

  it("missing metric is null", async () => {
    const record = JSON.parse(fixture("record-ok"));
    delete record.record.metrics.interaction_to_next_paint;
    const result = await fetchCrux("https://www.monarch.com", {
      apiKey: "k",
      fetch: reply(200, JSON.stringify(record)),
    });
    expect(result.status === "ok" && result.p75.inp).toBeNull();
  });

  it("posts the documented request without leaking the key into errors", async () => {
    let seen: { url: string; init: RequestInit } | undefined;
    const spy = (async (url: string, init: RequestInit) => {
      seen = { url, init };
      return new Response("{}", { status: 500 });
    }) as unknown as typeof fetch;
    const err = await fetchCrux("https://x.test", {
      apiKey: "SECRET",
      fetch: spy,
    }).catch((e: Error) => e);
    expect(seen?.url).toBe(
      "https://chromeuxreport.googleapis.com/v1/records:queryRecord?key=SECRET",
    );
    expect(seen?.init.method).toBe("POST");
    expect(JSON.parse(seen?.init.body as string)).toEqual({
      origin: "https://x.test",
      formFactor: "PHONE",
      metrics: [
        "largest_contentful_paint",
        "interaction_to_next_paint",
        "cumulative_layout_shift",
      ],
    });
    expect((err as Error).message).not.toContain("SECRET");
  });
});
