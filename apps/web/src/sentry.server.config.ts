import * as Sentry from "@sentry/nextjs";
import { sentryOptions } from "./lib/sentry-options";

const options = sentryOptions(
  process.env.NEXT_PUBLIC_SENTRY_DSN,
  process.env.VERCEL_ENV,
);

if (options) {
  Sentry.init({
    ...options,
    // The function's host name says nothing about the service.
    serverName: "web",
    // @vercel/otel owns the tracer provider; the integration stamps each event
    // with the active OpenTelemetry span so it opens the same trace.
    enableOpenTelemetrySetup: false,
    integrations: [Sentry.openTelemetryIntegration()],
  });
}
