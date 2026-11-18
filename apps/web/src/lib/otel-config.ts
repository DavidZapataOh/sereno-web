import { parseKeyPairsIntoRecord } from "@opentelemetry/core";
import type { Span, SpanProcessor } from "@opentelemetry/sdk-trace-base";
import { OTLPHttpProtoTraceExporter, type Configuration } from "@vercel/otel";

const URL_KEYS = ["url.full", "http.url", "http.target"];
// Set by @vercel/otel on every root span from the request headers; the referer
// carries the previous page's query string.
const HEADER_KEYS = ["http.user_agent", "user_agent.original", "http.referer"];

const QUERY = /[?#][\s\S]*$/;
const QUERY_AFTER_PATH = /(\/[^\s?#]*)[?#][\s\S]*$/;
const USERINFO = /([a-z][a-z0-9+.-]*:\/\/)[^\s/?#]*@/gi;

/**
 * Keeps personal data out of exported spans: request headers, and the query,
 * fragment and `user:password@` of URLs and span names (`?phone=…`). It runs
 * in `onEnding`, while the span is still writable, so it also catches what is
 * set after the span started.
 */
class UrlRedactor implements SpanProcessor {
  onStart(): void {}

  onEnding(span: Span): void {
    // The span API cannot remove an attribute; the SDK keeps them in this object.
    const attributes = span.attributes as Record<string, unknown>;
    for (const key of HEADER_KEYS) delete attributes[key];
    for (const key of URL_KEYS) {
      const value = attributes[key];
      if (typeof value === "string") {
        span.setAttribute(
          key,
          value.replace(QUERY, "").replace(USERINFO, "$1"),
        );
      }
    }
    span.updateName(
      span.name.replace(QUERY_AFTER_PATH, "$1").replace(USERINFO, "$1"),
    );
  }

  onEnd(): void {}

  forceFlush(): Promise<void> {
    return Promise.resolve();
  }

  shutdown(): Promise<void> {
    return Promise.resolve();
  }
}

function apiOrigin(value: string | undefined): string | null {
  if (!value) return null;
  try {
    const url = new URL(value);
    if (url.protocol === "https:" || url.protocol === "http:") {
      return `${url.origin}/`;
    }
  } catch {}
  console.warn(
    "[otel] API_ORIGIN is not an http(s) URL; no trace context is propagated",
  );
  return null;
}

/**
 * OpenTelemetry setup of the web's server, from `process.env`. Spans go over
 * OTLP/HTTP only to the stack's Collector (OTEL_EXPORTER_OTLP_TRACES_ENDPOINT,
 * with the bearer token in OTEL_EXPORTER_OTLP_HEADERS), never to Vercel. The
 * trace context reaches the API and no one else: PostHog, Neon and Meta never
 * receive `traceparent`.
 */
export function otelConfig(
  env: Record<string, string | undefined>,
): Configuration {
  const origin = apiOrigin(env.API_ORIGIN);
  return {
    serviceName: "web",
    // Without "auto", @vercel/otel registers no exporter of its own.
    spanProcessors: [new UrlRedactor()],
    // No endpoint (local development without the Collector): nothing is exported.
    traceExporter: env.OTEL_EXPORTER_OTLP_TRACES_ENDPOINT
      ? new OTLPHttpProtoTraceExporter({
          url: env.OTEL_EXPORTER_OTLP_TRACES_ENDPOINT,
          headers: parseKeyPairsIntoRecord(env.OTEL_EXPORTER_OTLP_HEADERS),
        })
      : undefined,
    // Vercel names its environments production/preview; the Collector of each
    // stack labels the spans with its own (prod/staging) when this is absent.
    attributes: { "deployment.environment.name": undefined, env: undefined },
    instrumentationConfig: {
      fetch: {
        propagateContextUrls: origin ? [origin] : [],
        // @vercel/otel also propagates to the deployment's own host and to
        // localhost; the own host proxies /ingest to PostHog.
        dontPropagateContextUrls: origin
          ? [
              new RegExp(
                `^(?!${origin.replace(/[.*+?^${}()|[\]\\/]/g, "\\$&")})`,
              ),
            ]
          : ["*"],
      },
    },
  };
}
