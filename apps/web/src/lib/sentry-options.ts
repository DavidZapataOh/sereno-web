import { scrubEvent } from "./sentry-scrub";

// The services' environments: previews call the staging API.
const ENVIRONMENTS: Record<string, string> = {
  production: "prod",
  preview: "staging",
};

/**
 * Sentry options the server, edge and browser SDKs share, or `null` without a
 * DSN: then Sentry stays off and the web runs without it.
 *
 * Sentry receives errors only: traces go through OpenTelemetry to our
 * Collector, so Sentry tracing stays disabled (no `tracesSampleRate`) and the
 * SDK sends no spans. It collects no request, user or body data, and every
 * event goes through {@link scrubEvent}.
 */
export function sentryOptions(
  dsn: string | undefined,
  vercelEnv: string | undefined,
) {
  if (!dsn) return null;
  return {
    dsn,
    environment: ENVIRONMENTS[vercelEnv ?? ""] ?? "local",
    dataCollection: {
      userInfo: false,
      cookies: false,
      httpHeaders: false,
      httpBodies: [],
      urlQueryParams: false,
      graphQL: { document: false, variables: false },
      genAI: { inputs: false, outputs: false },
      mcp: { inputs: false, outputs: false },
      databaseQueryData: false,
      queues: false,
      stackFrameVariables: false,
    },
    beforeSend: scrubEvent,
  };
}
