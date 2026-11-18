import type { Span, SpanProcessor } from "@opentelemetry/sdk-trace-base";
import type { Configuration } from "@vercel/otel";

const URL_KEYS = ["url.full", "http.url", "http.target"];

function withoutQuery(text: string): string {
  return text.replace(/[?#][\s\S]*$/, "");
}

/**
 * Drops the query and fragment from URLs and span names, where personal data
 * travels (`?phone=…`). It runs in `onEnding`, while the span is still
 * writable, so it also catches attributes set after the span started.
 */
class UrlQueryRedactor implements SpanProcessor {
  onStart(): void {}

  onEnding(span: Span): void {
    for (const key of URL_KEYS) {
      const value = span.attributes[key];
      if (typeof value === "string")
        span.setAttribute(key, withoutQuery(value));
    }
    span.updateName(withoutQuery(span.name));
  }

  onEnd(): void {}

  forceFlush(): Promise<void> {
    return Promise.resolve();
  }

  shutdown(): Promise<void> {
    return Promise.resolve();
  }
}

/**
 * OpenTelemetry setup of the web's server. Spans go over OTLP/HTTP to the
 * stack's Collector, read by @vercel/otel from OTEL_EXPORTER_OTLP_TRACES_ENDPOINT
 * and OTEL_EXPORTER_OTLP_HEADERS. The trace context reaches the API and no one
 * else: PostHog, Neon and Meta never receive `traceparent`.
 */
export function otelConfig(env: { API_ORIGIN?: string }): Configuration {
  const origin = env.API_ORIGIN ? `${new URL(env.API_ORIGIN).origin}/` : null;
  return {
    serviceName: "web",
    spanProcessors: ["auto", new UrlQueryRedactor()],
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
