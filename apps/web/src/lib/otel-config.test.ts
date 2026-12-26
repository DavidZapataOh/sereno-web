import { once } from "node:events";
import { createServer, type IncomingHttpHeaders, type Server } from "node:http";
import type { AddressInfo } from "node:net";
import { trace, type ProxyTracerProvider } from "@opentelemetry/api";
import {
  InMemorySpanExporter,
  SimpleSpanProcessor,
  type BasicTracerProvider,
} from "@opentelemetry/sdk-trace-base";
import { OTLPHttpProtoTraceExporter, registerOTel } from "@vercel/otel";
import { afterAll, beforeAll, expect, test, vi } from "vitest";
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
  process.env.VERCEL_ENV = "preview";
  const config = otelConfig({
    API_ORIGIN: api.url,
    OTEL_EXPORTER_OTLP_TRACES_ENDPOINT: `${collector.url}/v1/traces`,
    // The format the deployment stores in the sensitive Vercel variable.
    OTEL_EXPORTER_OTLP_HEADERS: "Authorization=Bearer test-token",
  });
  registerOTel({
    ...config,
    spanProcessors: [
      ...(config.spanProcessors ?? []),
      new SimpleSpanProcessor(exporter),
    ],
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

test("keeps names without a URL path and drops credentials from URLs", async () => {
  await flush();
  exporter.reset();
  const tracer = trace.getTracer("test");
  for (const name of ["is ready?", "C# build"]) {
    tracer.startActiveSpan(name, (span) => span.end());
  }
  tracer.startActiveSpan(
    "fetch GET https://ana:p@ss@api.sereno.finance/v1/me",
    {
      attributes: {
        "http.url": "https://ana:p@ss@api.sereno.finance/v1/me",
        "url.full": "https://ana@api.sereno.finance/v1/me?x=1",
      },
    },
    (span) => span.end(),
  );
  await flush();

  const [ready, build, credentials] = exporter.getFinishedSpans();
  expect(ready.name).toBe("is ready?");
  expect(build.name).toBe("C# build");
  expect(credentials.name).toBe("fetch GET https://api.sereno.finance/v1/me");
  expect(credentials.attributes["http.url"]).toBe(
    "https://api.sereno.finance/v1/me",
  );
  expect(credentials.attributes["url.full"]).toBe(
    "https://api.sereno.finance/v1/me",
  );
});

test("drops request headers from root spans and never reports to Vercel", async () => {
  const reportSpans = vi.fn();
  const context = Symbol.for("@vercel/request-context");
  const global = globalThis as Record<symbol, unknown>;
  global[context] = {
    get: () => ({
      headers: {
        host: "sereno.finance",
        "user-agent": "Mozilla/5.0 (iPhone)",
        referer: "https://sereno.finance/medidor?phone=3001234567",
      },
      waitUntil() {},
      url: "https://sereno.finance/medidor",
      telemetry: { reportSpans },
    }),
  };
  await flush();
  exporter.reset();
  try {
    // The current semantic-convention name, as other instrumentations set it.
    const attributes = { "user_agent.original": "Mozilla/5.0 (iPhone)" };
    trace
      .getTracer("test")
      .startActiveSpan("GET /", { attributes }, (span) => span.end());
    await flush();
  } finally {
    delete global[context];
  }

  const [root] = exporter.getFinishedSpans();
  // Read from the same request context, so the headers were there to drop.
  expect(root.attributes["http.host"]).toBe("sereno.finance");
  expect(root.attributes).not.toHaveProperty("http.user_agent");
  expect(root.attributes).not.toHaveProperty("user_agent.original");
  expect(root.attributes).not.toHaveProperty("http.referer");
  expect(reportSpans).not.toHaveBeenCalled();
});

test("registers only the exporter to the Collector, and none without an endpoint", () => {
  const config = otelConfig({
    OTEL_EXPORTER_OTLP_TRACES_ENDPOINT: "https://otel.sereno.finance/v1/traces",
  });
  expect(config.spanProcessors).not.toContain("auto");
  expect(config.traceExporter).toBeInstanceOf(OTLPHttpProtoTraceExporter);

  const local = otelConfig({});
  expect(local.spanProcessors).not.toContain("auto");
  expect(local.traceExporter).toBeUndefined();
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

test("propagates nowhere and warns once on a malformed API origin", () => {
  const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
  try {
    for (const API_ORIGIN of [
      "api.sereno.finance",
      "ftp://api.sereno.finance",
    ]) {
      warn.mockClear();
      const fetchConfig = otelConfig({ API_ORIGIN }).instrumentationConfig
        ?.fetch;
      expect(fetchConfig?.propagateContextUrls).toEqual([]);
      expect(fetchConfig?.dontPropagateContextUrls).toEqual(["*"]);
      expect(warn).toHaveBeenCalledTimes(1);
    }
    warn.mockClear();
    otelConfig({ API_ORIGIN: "https://api.sereno.finance" });
    expect(warn).not.toHaveBeenCalled();
  } finally {
    warn.mockRestore();
  }
});
