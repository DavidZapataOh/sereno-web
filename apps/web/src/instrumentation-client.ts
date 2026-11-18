// As Sentry's Loader Script does in its default lazy mode: the browser SDK
// loads on the first uncaught error and reports it, so a page without errors
// downloads none of it.
if (process.env.NEXT_PUBLIC_SENTRY_DSN) {
  const pending: { error: unknown; mechanism: string }[] = [];
  const report = (error: unknown, mechanism: string) => {
    if (pending.push({ error, mechanism }) > 1) return;
    void import("./lib/sentry-browser").then(({ initSentry }) => {
      // From here on the SDK's own handlers report errors.
      removeEventListener("error", onError);
      removeEventListener("unhandledrejection", onRejection);
      initSentry(pending);
    });
  };
  const onError = (event: ErrorEvent) =>
    report(event.error ?? event.message, "onerror");
  const onRejection = (event: PromiseRejectionEvent) =>
    report(event.reason, "onunhandledrejection");
  addEventListener("error", onError);
  addEventListener("unhandledrejection", onRejection);
}
