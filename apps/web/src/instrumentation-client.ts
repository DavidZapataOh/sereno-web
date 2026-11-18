import { loadOnFirstError } from "./lib/sentry-loader";

if (process.env.NEXT_PUBLIC_SENTRY_DSN) {
  loadOnFirstError(window, () =>
    import("./lib/sentry-browser").then(({ initSentry }) => initSentry),
  );
}
