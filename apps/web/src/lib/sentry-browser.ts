import { captureException, init } from "@sentry/nextjs";
import type { PendingError } from "./sentry-loader";
import { sentryOptions } from "./sentry-options";

/**
 * Starts the browser SDK and reports the uncaught errors that loaded it.
 * Release health is left out: sessions would start only on pages that failed.
 */
export function initSentry(errors: PendingError[]) {
  const options = sentryOptions(
    process.env.NEXT_PUBLIC_SENTRY_DSN,
    process.env.NEXT_PUBLIC_VERCEL_ENV,
  );
  if (!options) return;
  init({
    ...options,
    integrations: (defaults) =>
      defaults.filter(({ name }) => name !== "BrowserSession"),
  });
  for (const { error, mechanism } of errors) {
    captureException(error, { mechanism: { type: mechanism, handled: false } });
  }
}
