import * as Sentry from "@sentry/nextjs";
import { registerOTel } from "@vercel/otel";
import { otelConfig } from "./lib/otel-config";

export async function register() {
  // OpenTelemetry first: Sentry reads the active span from its provider.
  registerOTel(otelConfig(process.env));
  if (process.env.NEXT_RUNTIME === "nodejs") {
    await import("./sentry.server.config");
  }
  if (process.env.NEXT_RUNTIME === "edge") {
    await import("./sentry.edge.config");
  }
}

// Errors from Server Components, route handlers and proxies.
export const onRequestError = Sentry.captureRequestError;
