import { once } from "node:events";
import { createServer, type IncomingHttpHeaders, type Server } from "node:http";
import type { AddressInfo } from "node:net";
import { trace, type ProxyTracerProvider } from "@opentelemetry/api";
import {
  InMemorySpanExporter,
  type BasicTracerProvider,
} from "@opentelemetry/sdk-trace-base";
import { registerOTel } from "@vercel/otel";
import { afterAll, beforeAll, expect, test } from "vitest";
import { otelConfig } from "./otel-config";

type Recorder = {
  url: string;
  requests: { path: string; headers: IncomingHttpHeaders }[];
  server: Server;
};

async function recorder(host: string): Promise<Recorder> {
  const requests: Recorder["requests"] = [];
  const server = createServer((req, res) => {
    req.resume();
    req.on("end", () => {
      requests.push({ path: req.url ?? "", headers: req.headers });
      res.end();
    });
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const { port } = server.address() as AddressInfo;
  return { url: `http://${host}:${port}`, requests, server };
}

const exporter = new InMemorySpanExporter();
let api: Recorder;
let thirdParty: Recorder;
let localhost: Recorder;
let collector: Recorder;

beforeAll(async () => {
  [api, thirdParty, localhost, collector] = await Promise.all([
    recorder("127.0.0.1"),
    recorder("127.0.0.1"),
    recorder("localhost"),
    recorder("127.0.0.1"),
  ]);
  process.env.OTEL_EXPORTER_OTLP_TRACES_ENDPOINT = `${collector.url}/v1/traces`;
  // The format the deployment stores in the sensitive Vercel variable.
  process.env.OTEL_EXPORTER_OTLP_HEADERS = "Authorization=Bearer test-token";
  process.env.VERCEL_ENV = "preview";
  registerOTel({
    ...otelConfig({ API_ORIGIN: api.url }),
    traceExporter: exporter,
  });
});

afterAll(() => {
  for (const { server } of [api, thirdParty, localhost, collector]) {
    server.close();
  }
});

async function flush() {
  const provider = (
    trace.getTracerProvider() as ProxyTracerProvider
  ).getDelegate() as BasicTracerProvider;
  await provider.forceFlush();
}

test("injects traceparent only into API fetches", async () => {
  const traceId = await trace
    .getTracer("test")
    .startActiveSpan("page", async (span) => {
      await fetch(`${api.url}/healthz`);
      await fetch(`${thirdParty.url}/ingest/e`);
      await fetch(`${localhost.url}/sql`);
      span.end();
      return span.spanContext().traceId;
    });

  expect(api.requests[0].headers.traceparent).toMatch(
    new RegExp(`^00-${traceId}-[0-9a-f]{16}-01$`),
  );
  expect(thirdParty.requests[0].headers.traceparent).toBeUndefined();
  expect(localhost.requests[0].headers.traceparent).toBeUndefined();
  expect(thirdParty.requests[0].headers.baggage).toBeUndefined();
});

test("drops query and fragment from exported URLs and span names", async () => {
  const query = "?phone=3001234567#x";
  await flush();
  exporter.reset();
  await trace
    .getTracer("test")
    .startActiveSpan("GET /medidor", async (span) => {
      await fetch(`${api.url}/v1/me${query}`);
      // Set after the span started, as instrumentations may do.
      span.setAttributes({
        "http.target": `/medidor${query}`,
        "url.full": "https://sereno.finance/medidor#phone-3001234567",
      });
      span.updateName(`GET /medidor${query}`);
      span.end();
    });
  await flush();

  expect(api.requests.at(-1)?.path).toBe("/v1/me?phone=3001234567");
  const spans = exporter.getFinishedSpans();
  const fetchSpan = spans.find((s) => s.attributes["http.url"]);
  const page = spans.find((s) => s.attributes["http.target"]);
  expect(fetchSpan?.attributes["http.url"]).toBe(`${api.url}/v1/me`);
  expect(fetchSpan?.name).toBe(`fetch GET ${api.url}/v1/me`);
  expect(page?.attributes["http.target"]).toBe("/medidor");
  expect(page?.attributes["url.full"]).toBe("https://sereno.finance/medidor");
  expect(page?.name).toBe("GET /medidor");
  expect(JSON.stringify(spans.map((s) => [s.name, s.attributes]))).not.toMatch(
    /3001234567|#x/,
  );
});

test("names the service web and leaves the environment to the Collector", async () => {
  await trace.getTracer("test").startActiveSpan("resource", (span) => {
    span.end();
  });
  await flush();

  const { attributes } = exporter.getFinishedSpans().at(-1)!.resource;
  expect(attributes["service.name"]).toBe("web");
  expect(attributes).not.toHaveProperty("deployment.environment.name");
  expect(attributes).not.toHaveProperty("env");
});

test("exports OTLP to the configured endpoint with the configured header", async () => {
  await trace.getTracer("test").startActiveSpan("export", (span) => {
    span.end();
  });
  await flush();

  const exports = collector.requests.filter((r) => r.path === "/v1/traces");
  expect(exports.length).toBeGreaterThan(0);
  expect(exports[0].headers.authorization).toBe("Bearer test-token");
  expect(exports[0].headers["content-type"]).toBe("application/x-protobuf");
});

test("never matches a host that only starts like the API origin", () => {
  const { propagateContextUrls = [], dontPropagateContextUrls = [] } =
    otelConfig({ API_ORIGIN: "https://api.sereno.finance" })
      .instrumentationConfig?.fetch ?? {};
  // The matching rule of @vercel/otel's fetch instrumentation: a string is a prefix, a RegExp is tested.
  const matches = (list: (string | RegExp)[], url: string) =>
    list.some((m) => (typeof m === "string" ? url.startsWith(m) : m.test(url)));
  const propagates = (url: string) =>
    !matches(dontPropagateContextUrls, url) &&
    matches(propagateContextUrls, url);

  expect(propagates("https://api.sereno.finance/v1/me")).toBe(true);
  expect(propagates("https://api.sereno.finance.example.com/")).toBe(false);
  expect(propagates("https://api.sereno.finance:8443/")).toBe(false);
  expect(propagates("https://sereno.finance/ingest/e")).toBe(false);
});

test("propagates nowhere without an API origin", () => {
  const fetchConfig = otelConfig({}).instrumentationConfig?.fetch;
  expect(fetchConfig?.propagateContextUrls).toEqual([]);
  expect(fetchConfig?.dontPropagateContextUrls).toEqual(["*"]);
});
