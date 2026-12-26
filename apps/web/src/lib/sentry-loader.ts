export type PendingError = { error: unknown; mechanism: string };

/**
 * As Sentry's Loader Script does in its default lazy mode: loads the SDK on
 * the first uncaught error on `target` and hands it the errors seen until it
 * is ready, so a page without errors downloads none of it. If the SDK fails
 * to load, the next error tries again.
 */
export function loadOnFirstError(
  target: EventTarget,
  load: () => Promise<(errors: PendingError[]) => void>,
) {
  let pending: PendingError[] = [];
  const report = (error: unknown, mechanism: string) => {
    if (pending.push({ error, mechanism }) > 1) return;
    load().then(
      (init) => {
        // From here on the SDK's own handlers report errors.
        target.removeEventListener("error", onError);
        target.removeEventListener("unhandledrejection", onRejection);
        init(pending);
      },
      () => {
        pending = [];
      },
    );
  };
  const onError = (event: Event) => {
    const { error, message } = event as ErrorEvent;
    // A cross-origin script hides its error: nothing to report.
    if (error == null && message === "Script error.") return;
    report(error ?? message, "onerror");
  };
  const onRejection = (event: Event) =>
    report((event as PromiseRejectionEvent).reason, "onunhandledrejection");
  target.addEventListener("error", onError);
  target.addEventListener("unhandledrejection", onRejection);
}
